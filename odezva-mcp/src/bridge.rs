//! The MCP server: the services' operations as tools, each call one
//! request to its service, beside the few tools of `jobs.rs` and the
//! resources of `resources.rs`.

use crate::{
    backend::{Backend, Response},
    jobs::{self, Waiting},
    tools::{Operation, Skipped, operations},
};
use hyper::Method;
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation,
        ListResourcesResult, ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams,
        ReadResourceResponse, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// The most a tool returns inline, in bytes; past it the answer is a link.
pub const MAX_RESULT: usize = 64 * 1024;

pub(crate) const INSTRUCTIONS: &str = "Odezva is an electromagnetic simulator. `editor_` tools \
    create, change and save projects in the project editor; `jobs_` tools run them and \
    read their results on job services. Edits mark a project's model outdated: \
    `editor_update_model` rebuilds it and lists its issues. `run_setup` runs a setup on \
    the least busy job service, `jobs_wait` waits for the job, and `jobs_results` lists \
    what it made. The resources hold the project file's JSON Schema, each job service's \
    solvers, and Odezva's book.";

/// What a service is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Editor,
    Jobs,
}

impl Kind {
    pub fn prefix(self) -> &'static str {
        match self {
            Kind::Editor => "editor_",
            Kind::Jobs => "jobs_",
        }
    }
}

/// One service: what it is and where its requests go. Its name, for the
/// agent and in resource links, is `editor` or the job service's own.
pub struct Service {
    pub kind: Kind,
    pub name: String,
    pub backend: Arc<dyn Backend>,
}

impl Service {
    pub fn editor(backend: Arc<dyn Backend>) -> Self {
        Self {
            kind: Kind::Editor,
            name: "editor".into(),
            backend,
        }
    }

    pub fn jobs(backend: Arc<dyn Backend>) -> Self {
        Self {
            kind: Kind::Jobs,
            name: "jobs".into(),
            backend,
        }
    }
}

struct Entry {
    operation: Operation,
    tool: Tool,
    kind: Kind,
}

/// The toolset of the tools written by hand.
pub const HAND_TOOLSET: &str = "jobs";

pub struct Bridge {
    pub(crate) services: Vec<Service>,
    entries: Vec<Entry>,
    extra: Vec<Tool>,
    skipped: Vec<Skipped>,
    /// Which job service each job the agent has met is on.
    located: Mutex<HashMap<String, usize>>,
    pub(crate) max_result: usize,
    pub(crate) book: Option<PathBuf>,
}

/// Names a resource link may not take, as they are taken by other
/// resources.
const RESERVED: [&str; 2] = ["editor", "book"];

impl Bridge {
    /// Reads each service's OpenAPI document, and each job service's name
    /// from its status. A service that doesn't answer is left out, with a
    /// warning, so the others still serve.
    pub async fn connect(services: Vec<Service>, book: Option<PathBuf>) -> Result<Self, String> {
        let mut documents = Vec::new();
        let mut kept: Vec<Service> = Vec::new();
        for mut service in services {
            let document = match get_json(service.backend.as_ref(), "/api/openapi.json").await {
                Ok(document) => document,
                Err(error) => {
                    tracing::warn!("{} is left out: {error}", service.backend.address());
                    continue;
                }
            };
            if service.kind == Kind::Jobs {
                let status = get_json(service.backend.as_ref(), "/api/status").await;
                let own = status
                    .ok()
                    .and_then(|status| status.get("name").and_then(Value::as_str).map(slug))
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| "jobs".into());
                let mut name = own.clone();
                let mut count = 1;
                while RESERVED.contains(&name.as_str()) || kept.iter().any(|kept| kept.name == name)
                {
                    count += 1;
                    name = format!("{own}-{count}");
                }
                service.name = name;
            }
            documents.push(document);
            kept.push(service);
        }
        Self::new(kept, &documents, book)
    }

    /// The tools of `services`, from their documents in the same order:
    /// the editor's, and the first job service's for all of them.
    pub fn new(
        services: Vec<Service>,
        documents: &[Value],
        book: Option<PathBuf>,
    ) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut skipped = Vec::new();
        let several = services
            .iter()
            .filter(|service| service.kind == Kind::Jobs)
            .count()
            > 1;
        let names: Vec<String> = services
            .iter()
            .filter(|service| service.kind == Kind::Jobs)
            .map(|service| service.name.clone())
            .collect();
        for kind in [Kind::Editor, Kind::Jobs] {
            let Some(document) = services
                .iter()
                .zip(documents)
                .find(|(service, _)| service.kind == kind)
                .map(|(_, document)| document)
            else {
                continue;
            };
            let (tools, skips) = operations(document, kind.prefix())?;
            skipped.extend(skips);
            for mut operation in tools {
                if kind == Kind::Jobs && several {
                    add_service(&mut operation.input_schema, &names, &operation.method);
                }
                let tool = tool(&operation)?;
                entries.push(Entry {
                    operation,
                    tool,
                    kind,
                });
            }
        }
        let has = |kind| {
            services
                .iter()
                .any(|service: &Service| service.kind == kind)
        };
        let extra = jobs::tools(
            has(Kind::Editor),
            has(Kind::Jobs),
            several.then_some(names.as_slice()),
        );
        let mut seen = std::collections::BTreeSet::new();
        for name in entries
            .iter()
            .map(|entry| entry.tool.name.as_ref())
            .chain(extra.iter().map(|tool| tool.name.as_ref()))
        {
            if !seen.insert(name.to_owned()) {
                return Err(format!("the tool name {name} is used twice"));
            }
        }
        Ok(Self {
            services,
            entries,
            extra,
            skipped,
            located: Mutex::default(),
            max_result: MAX_RESULT,
            book,
        })
    }

    pub fn tools(&self) -> Vec<Tool> {
        self.entries
            .iter()
            .map(|entry| entry.tool.clone())
            .chain(self.extra.iter().cloned())
            .collect()
    }

    /// Each tool's name and toolset.
    pub fn toolsets(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .map(|entry| {
                (
                    entry.operation.name.clone(),
                    entry.operation.toolset.clone(),
                )
            })
            .chain(
                self.extra
                    .iter()
                    .map(|tool| (tool.name.to_string(), HAND_TOOLSET.to_owned())),
            )
            .collect()
    }

    /// Keeps only the tools of `toolsets`; a name there is no toolset of
    /// is an error that lists them.
    pub fn select(&mut self, toolsets: &[String]) -> Result<(), String> {
        let known: std::collections::BTreeSet<String> = self
            .toolsets()
            .into_iter()
            .map(|(_, toolset)| toolset)
            .collect();
        if let Some(unknown) = toolsets.iter().find(|toolset| !known.contains(*toolset)) {
            let known: Vec<_> = known.into_iter().collect();
            return Err(format!(
                "there is no toolset {unknown}; there are {}",
                known.join(", ")
            ));
        }
        let chosen = |toolset: &str| toolsets.iter().any(|chosen| chosen == toolset);
        self.entries
            .retain(|entry| chosen(&entry.operation.toolset));
        if !chosen(HAND_TOOLSET) {
            self.extra.clear();
        }
        Ok(())
    }

    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    pub(crate) fn editor(&self) -> Option<usize> {
        self.services
            .iter()
            .position(|service| service.kind == Kind::Editor)
    }

    pub(crate) fn job_services(&self) -> impl Iterator<Item = (usize, &Service)> {
        self.services
            .iter()
            .enumerate()
            .filter(|(_, service)| service.kind == Kind::Jobs)
    }

    /// Calls the tool `name`. A service's error status, or an argument it
    /// can't take, comes back as an error result for the agent to read.
    pub async fn call(
        &self,
        name: &str,
        mut arguments: Map<String, Value>,
        waiting: Option<Waiting>,
    ) -> CallToolResult {
        if self.extra.iter().any(|tool| tool.name == name) {
            return jobs::call(self, name, arguments, waiting).await;
        }
        let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.operation.name == name)
        else {
            return failure(format!("there is no tool {name}"));
        };
        let service = match entry.kind {
            Kind::Editor => self.editor().expect("the editor's tools come with it"),
            Kind::Jobs => match self.route(&entry.operation, &mut arguments).await {
                Ok(service) => service,
                Err(error) => return failure(error),
            },
        };
        let (uri, body) = match request(&entry.operation, arguments) {
            Ok(request) => request,
            Err(error) => return failure(error),
        };
        let response = match self.services[service]
            .backend
            .send(entry.operation.method.clone(), uri.clone(), body)
            .await
        {
            Ok(response) => response,
            Err(error) => return failure(format!("the service did not answer: {error}")),
        };
        if entry.kind == Kind::Jobs {
            self.remember(service, &response);
        }
        self.answer(service, &uri, response)
    }

    /// The job service a `jobs_` call goes to: the one it names, the one its
    /// job is on, the least busy for a new job, or else the first.
    async fn route(
        &self,
        operation: &Operation,
        arguments: &mut Map<String, Value>,
    ) -> Result<usize, String> {
        let services: Vec<usize> = self.job_services().map(|(index, _)| index).collect();
        if services.len() == 1 {
            return Ok(services[0]);
        }
        if let Some(name) = arguments.remove("service").filter(|name| !name.is_null()) {
            return self.named(&name);
        }
        if let Some(job) = arguments.get("job_id").and_then(Value::as_str) {
            return self.locate(job).await;
        }
        if operation.method == Method::POST {
            return self.least_busy().await;
        }
        services
            .first()
            .copied()
            .ok_or_else(|| "no job service".into())
    }

    pub(crate) fn named(&self, name: &Value) -> Result<usize, String> {
        let name = name.as_str().unwrap_or_default();
        self.job_services()
            .find(|(_, service)| service.name == name)
            .map(|(index, _)| index)
            .ok_or_else(|| {
                let names: Vec<_> = self
                    .job_services()
                    .map(|(_, service)| service.name.as_str())
                    .collect();
                format!(
                    "there is no job service {name}; there are {}",
                    names.join(", ")
                )
            })
    }

    /// The job service that has `job`, asking each the first time.
    pub(crate) async fn locate(&self, job: &str) -> Result<usize, String> {
        if let Some(&service) = self.located.lock().expect("not poisoned").get(job) {
            return Ok(service);
        }
        for (index, service) in self.job_services() {
            let uri = format!("/api/jobs/{}", encode(job));
            if let Ok(response) = service.backend.send(Method::GET, uri, None).await
                && response.status == 200
            {
                self.located
                    .lock()
                    .expect("not poisoned")
                    .insert(job.to_owned(), index);
                return Ok(index);
            }
        }
        Err(format!("no job service knows the job {job}"))
    }

    /// Notes which service a job it answered is on.
    pub(crate) fn remember(&self, service: usize, response: &Response) {
        if !(200..300).contains(&response.status) {
            return;
        }
        if let Ok(job) = serde_json::from_slice::<Value>(&response.body)
            && job.get("state").is_some()
            && let Some(id) = job.get("id").and_then(Value::as_str)
        {
            self.located
                .lock()
                .expect("not poisoned")
                .insert(id.to_owned(), service);
        }
    }

    /// The least busy job service, by the GUI's rule: jobs per worker,
    /// then the machine's load per core; the first among equals.
    pub(crate) async fn least_busy(&self) -> Result<usize, String> {
        let mut best: Option<(usize, (f64, f64))> = None;
        for (index, service) in self.job_services() {
            let Ok(status) = get_json(service.backend.as_ref(), "/api/status").await else {
                continue;
            };
            let number = |key: &str| status.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let jobs = (number("running") + number("queued")) / number("workers").max(1.0);
            let machine = &status["machine"];
            let load = match (machine["load"].as_f64(), machine["cores"].as_f64()) {
                (Some(load), Some(cores)) if cores > 0.0 => load / cores,
                _ => 0.0,
            };
            let better = match best {
                None => true,
                Some((_, (best_jobs, best_load))) => {
                    jobs < best_jobs || (jobs == best_jobs && load < best_load - LOAD_MARGIN)
                }
            };
            if better {
                best = Some((index, (jobs, load)));
            }
        }
        best.map(|(index, _)| index)
            .ok_or_else(|| "no job service answers its status".into())
    }

    /// A response as a tool result: its JSON or text, a link past the
    /// limit, or the service's error.
    pub(crate) fn answer(&self, service: usize, uri: &str, response: Response) -> CallToolResult {
        let text = String::from_utf8_lossy(&response.body).into_owned();
        if !(200..300).contains(&response.status) {
            return failure(format!("HTTP {}: {text}", response.status));
        }
        if text.is_empty() {
            return success(format!("Done (HTTP {}).", response.status));
        }
        if response.body.len() > self.max_result {
            return self.link(service, uri, &response);
        }
        success(compact(&response.content_type, text))
    }

    /// An answer too large to return, as a resource the agent may read.
    fn link(&self, service: usize, uri: &str, response: &Response) -> CallToolResult {
        let link = format!(
            "odezva://{}/{}",
            self.services[service].name,
            uri.trim_start_matches("/api/")
        );
        let mime = response
            .content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        let text = format!(
            "The answer is {} KiB, past the {} KiB a tool returns. Read it as the resource \
             {link} only if you need all of it; else ask for less where the tool lets you, \
             such as an array's frames with `start` and `count`.",
            response.body.len() / 1024,
            self.max_result / 1024
        );
        serde_json::from_value(json!({
            "content": [
                { "type": "text", "text": text },
                {
                    "type": "resource_link",
                    "uri": link,
                    "name": uri.trim_start_matches("/api/"),
                    "mimeType": if mime.is_empty() { "application/json" } else { mime },
                    "size": response.body.len(),
                },
            ],
            "isError": false,
        }))
        .expect("a valid tool result")
    }
}

/// Machine loads per core closer than this count as equal, as in the GUI.
const LOAD_MARGIN: f64 = 0.05;

/// A job service's name as a resource link takes it.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

/// Lets the agent pick a job service, where there are several.
fn add_service(schema: &mut Map<String, Value>, names: &[String], method: &Method) {
    let default = if *method == Method::POST {
        "the least busy one"
    } else {
        "the job's own, or the first"
    };
    if let Some(Value::Object(properties)) = schema.get_mut("properties") {
        properties.insert(
            "service".into(),
            json!({
                "type": "string",
                "enum": names,
                "description": format!("The job service to ask; by default {default}."),
            }),
        );
    }
}

pub(crate) async fn get_json(backend: &dyn Backend, uri: &str) -> Result<Value, String> {
    let response = backend.send(Method::GET, uri.into(), None).await?;
    if response.status != 200 {
        return Err(format!("{uri} answered HTTP {}", response.status));
    }
    serde_json::from_slice(&response.body).map_err(|error| error.to_string())
}

/// Compact JSON: an agent reads it as well, in fewer tokens.
pub(crate) fn compact(content_type: &str, text: String) -> String {
    if content_type.starts_with("application/json") {
        serde_json::from_str::<Value>(&text)
            .map(|value| value.to_string())
            .unwrap_or(text)
    } else {
        text
    }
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

pub(crate) fn scalar(name: &str, value: &Value) -> Result<String, String> {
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
pub(crate) fn encode(text: &str) -> String {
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

pub(crate) fn success(text: String) -> CallToolResult {
    result(text, false)
}

pub(crate) fn failure(text: String) -> CallToolResult {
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
        info.capabilities =
            serde_json::from_value::<ServerCapabilities>(json!({ "tools": {}, "resources": {} }))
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
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arguments = request.arguments.unwrap_or_default();
        let waiting = Waiting {
            peer: context.peer.clone(),
            token: context.meta.get_progress_token(),
            cancel: context.ct.clone(),
        };
        Ok(CallToolResponse::Complete(
            self.call(&request.name, arguments, Some(waiting)).await,
        ))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools().into_iter().find(|tool| tool.name == name)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(crate::resources::list(self))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        crate::resources::read(self, &request.uri)
            .await
            .map(ReadResourceResponse::Complete)
    }
}
