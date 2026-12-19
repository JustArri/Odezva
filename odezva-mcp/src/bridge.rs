//! The MCP server: the services' operations as tools, each call one
//! request to its service.

use crate::{
    backend::Backend,
    tools::{Operation, Skipped, operations},
};
use hyper::Method;
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The most a tool returns, in bytes; past it the agent is asked to ask
/// for less.
pub const MAX_RESULT: usize = 64 * 1024;

pub(crate) const INSTRUCTIONS: &str = "Odezva is an electromagnetic simulator. `editor_` tools \
    create, change and save projects in the project editor; `jobs_` tools run them and \
    read their results on a job service. Edits mark a project's model outdated: \
    `editor_update_model` rebuilds it and `editor_model` lists its issues. To run a \
    setup, get its spec with `editor_job_spec` and submit it with `jobs_submit_job`. \
    `editor_project_schema` gives the project file's JSON Schema.";

/// One service: its tools' prefix and where its requests go.
pub struct Service {
    pub prefix: String,
    pub backend: Arc<dyn Backend>,
}

struct Entry {
    operation: Operation,
    tool: Tool,
    service: usize,
}

pub struct Bridge {
    services: Vec<Service>,
    entries: Vec<Entry>,
    skipped: Vec<Skipped>,
}

impl Bridge {
    /// Reads each service's OpenAPI document. A service that doesn't
    /// answer is left out, with a warning, so the others still serve.
    pub async fn connect(services: Vec<Service>) -> Result<Self, String> {
        let mut documents = Vec::new();
        let mut kept = Vec::new();
        for service in services {
            match document(service.backend.as_ref()).await {
                Ok(document) => {
                    documents.push(document);
                    kept.push(service);
                }
                Err(error) => tracing::warn!("{} is left out: {error}", service.backend.address()),
            }
        }
        Self::new(kept, &documents)
    }

    /// The tools of `services`, from their documents in the same order.
    pub fn new(services: Vec<Service>, documents: &[Value]) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut skipped = Vec::new();
        for (index, (service, document)) in services.iter().zip(documents).enumerate() {
            let (tools, skips) = operations(document, &service.prefix)?;
            skipped.extend(skips);
            for operation in tools {
                let tool = tool(&operation)?;
                entries.push(Entry {
                    operation,
                    tool,
                    service: index,
                });
            }
        }
        Ok(Self {
            services,
            entries,
            skipped,
        })
    }

    pub fn tools(&self) -> Vec<Tool> {
        self.entries
            .iter()
            .map(|entry| entry.tool.clone())
            .collect()
    }

    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// Calls the tool `name`. A service's error status, or an argument it
    /// can't take, comes back as an error result for the agent to read.
    pub async fn call(&self, name: &str, arguments: Map<String, Value>) -> CallToolResult {
        let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.operation.name == name)
        else {
            return failure(format!("there is no tool {name}"));
        };
        let (uri, body) = match request(&entry.operation, arguments) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let backend = &self.services[entry.service].backend;
        let response = match backend
            .send(entry.operation.method.clone(), uri, body)
            .await
        {
            Ok(response) => response,
            Err(error) => return failure(format!("the service did not answer: {error}")),
        };
        let text = String::from_utf8_lossy(&response.body).into_owned();
        if !(200..300).contains(&response.status) {
            return failure(format!("HTTP {}: {text}", response.status));
        }
        if response.body.len() > MAX_RESULT {
            return failure(format!(
                "the answer is {} KiB, past the {} KiB a tool returns; ask for less, \
                 such as with `start` and `count` on arrays",
                response.body.len() / 1024,
                MAX_RESULT / 1024
            ));
        }
        if text.is_empty() {
            return success(format!("Done (HTTP {}).", response.status));
        }
        // Compact JSON: an agent reads it as well, in fewer tokens.
        let text = if response.content_type.starts_with("application/json") {
            serde_json::from_str::<Value>(&text)
                .map(|value| value.to_string())
                .unwrap_or(text)
        } else {
            text
        };
        success(text)
    }
}

async fn document(backend: &dyn Backend) -> Result<Value, String> {
    let response = backend
        .send(Method::GET, "/api/openapi.json".into(), None)
        .await?;
    if response.status != 200 {
        return Err(format!(
            "its OpenAPI document answered HTTP {}",
            response.status
        ));
    }
    serde_json::from_slice(&response.body).map_err(|error| error.to_string())
}

fn tool(operation: &Operation) -> Result<Tool, String> {
    let read_only = operation.method == Method::GET;
    let annotations = json!({
        "readOnlyHint": read_only,
        "destructiveHint": operation.method == Method::DELETE,
        "idempotentHint": operation.method != Method::POST,
        "openWorldHint": false,
    });
    serde_json::from_value(json!({
        "name": operation.name,
        "description": operation.description,
        "inputSchema": operation.input_schema,
        "annotations": annotations,
    }))
    .map_err(|error| format!("{}: {error}", operation.name))
}

/// The path and query, and the JSON body, from a call's arguments.
fn request(
    operation: &Operation,
    mut arguments: Map<String, Value>,
) -> Result<(String, Option<Vec<u8>>), String> {
    let mut path = format!("/api{}", operation.path.trim_start_matches("/api"));
    for name in &operation.path_params {
        let value = arguments
            .remove(name)
            .filter(|value| !value.is_null())
            .ok_or_else(|| format!("the argument `{name}` is required"))?;
        path = path.replace(&format!("{{{name}}}"), &encode(&scalar(name, &value)?));
    }
    let mut query = Vec::new();
    for name in &operation.query_params {
        if let Some(value) = arguments.remove(name).filter(|value| !value.is_null()) {
            query.push(format!(
                "{}={}",
                encode(name),
                encode(&scalar(name, &value)?)
            ));
        }
    }
    if !query.is_empty() {
        path = format!("{path}?{}", query.join("&"));
    }
    let body = if operation.body {
        arguments
            .remove("body")
            .map(|body| serde_json::to_vec(&body).expect("JSON serializes"))
    } else {
        None
    };
    if let Some(name) = arguments.keys().next() {
        let mut known: Vec<&str> = operation
            .path_params
            .iter()
            .chain(&operation.query_params)
            .map(String::as_str)
            .collect();
        if operation.body {
            known.push("body");
        }
        return Err(format!(
            "{} takes no argument `{name}`; it takes {}",
            operation.name,
            if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            }
        ));
    }
    Ok((path, body))
}

fn scalar(name: &str, value: &Value) -> Result<String, String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(flag.to_string()),
        _ => Err(format!(
            "the argument `{name}` must be a string, number or boolean"
        )),
    }
}

/// Percent-encodes all but the characters URIs leave unreserved.
fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn success(text: String) -> CallToolResult {
    result(text, false)
}

fn failure(text: String) -> CallToolResult {
    result(text, true)
}

fn result(text: String, error: bool) -> CallToolResult {
    serde_json::from_value(json!({
        "content": [{ "type": "text", "text": text }],
        "isError": error,
    }))
    .expect("a valid tool result")
}

impl ServerHandler for Bridge {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = serde_json::from_value::<ServerCapabilities>(json!({ "tools": {} }))
            .expect("valid capabilities");
        info.server_info = Implementation::new("odezva-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(serde_json::from_value(json!({ "tools": self.tools() })).expect("a valid tool list"))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        Ok(CallToolResponse::Complete(
            self.call(&request.name, arguments).await,
        ))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.entries
            .iter()
            .find(|entry| entry.operation.name == name)
            .map(|entry| entry.tool.clone())
    }
}
