//! Tools from a service's OpenAPI document: one per operation, unless its
//! handler skips it with an `x-mcp` extension.

use hyper::Method;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// The longest tool name MCP clients take.
pub const MAX_NAME: usize = 64;

/// One operation as a tool.
#[derive(Debug, Clone)]
pub struct Operation {
    pub name: String,
    /// Its toolset: its operation's tag.
    pub toolset: String,
    pub description: String,
    pub method: Method,
    /// The path, with `{name}` for each path parameter.
    pub path: String,
    pub path_params: Vec<String>,
    pub query_params: Vec<String>,
    /// Whether it takes a JSON body, as the argument `body`.
    pub body: bool,
    pub input_schema: Map<String, Value>,
}

/// An operation its handler keeps from being a tool, and why.
#[derive(Debug, Clone)]
pub struct Skipped {
    pub name: String,
    pub reason: String,
}

/// The operations of `document` as tools named with `prefix`, and those
/// skipped. An operation that can't be a tool and doesn't say why is an
/// error, as is a name used twice.
pub fn operations(
    document: &Value,
    prefix: &str,
) -> Result<(Vec<Operation>, Vec<Skipped>), String> {
    let schemas = document
        .pointer("/components/schemas")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let paths = document
        .get("paths")
        .and_then(Value::as_object)
        .ok_or("the OpenAPI document has no paths")?;
    let (mut tools, mut skipped, mut errors) = (Vec::new(), Vec::new(), Vec::new());
    for (path, item) in paths {
        let Some(item) = item.as_object() else {
            continue;
        };
        for (method, operation) in item {
            let Ok(method) = method.to_uppercase().parse::<Method>() else {
                continue;
            };
            if !matches!(
                method,
                Method::GET | Method::POST | Method::PUT | Method::PATCH | Method::DELETE
            ) {
                continue;
            }
            let id = operation
                .get("operationId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mcp = operation.get("x-mcp");
            let name = match mcp.and_then(|mcp| mcp.get("name")).and_then(Value::as_str) {
                Some(name) => format!("{prefix}{name}"),
                None => format!("{prefix}{id}"),
            };
            if let Some(reason) = mcp.and_then(|mcp| mcp.get("skip")) {
                skipped.push(Skipped {
                    name,
                    reason: reason.as_str().unwrap_or_default().to_owned(),
                });
                continue;
            }
            match operation_tool(&name, &method, path, operation, &schemas) {
                Ok(tool) => tools.push(tool),
                Err(error) => errors.push(format!("{method} {path} ({name}): {error}")),
            }
        }
    }
    let mut names = BTreeSet::new();
    for tool in &tools {
        if !names.insert(tool.name.as_str()) {
            errors.push(format!("the tool name {} is used twice", tool.name));
        }
    }
    if errors.is_empty() {
        Ok((tools, skipped))
    } else {
        Err(errors.join("\n"))
    }
}

fn operation_tool(
    name: &str,
    method: &Method,
    path: &str,
    operation: &Value,
    schemas: &Map<String, Value>,
) -> Result<Operation, String> {
    if name.len() > MAX_NAME || name.is_empty() {
        return Err(format!("the tool name must be 1 to {MAX_NAME} characters"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("the tool name takes letters, digits, `_` and `-` only".into());
    }
    let toolset = operation
        .get("tags")
        .and_then(Value::as_array)
        .and_then(|tags| tags.first())
        .and_then(Value::as_str)
        .ok_or("it has no tag, which makes its toolset")?
        .to_owned();
    let description = describe(operation, method, path)?;
    let mut properties = Map::new();
    let mut required = Vec::new();
    let (mut path_params, mut query_params) = (Vec::new(), Vec::new());
    for parameter in operation
        .get("parameters")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = parameter
            .get("name")
            .and_then(Value::as_str)
            .ok_or("a parameter has no name")?
            .to_owned();
        let mut schema = parameter.get("schema").cloned().unwrap_or(json!({}));
        if let (Some(description), Some(schema)) = (
            parameter.get("description").and_then(Value::as_str),
            schema.as_object_mut(),
        ) {
            schema.insert("description".into(), description.into());
        }
        match parameter.get("in").and_then(Value::as_str) {
            Some("path") => {
                required.push(Value::from(name.as_str()));
                path_params.push(name.clone());
            }
            Some("query") => {
                if parameter.get("required").and_then(Value::as_bool) == Some(true) {
                    required.push(Value::from(name.as_str()));
                }
                query_params.push(name.clone());
            }
            Some(place) => {
                return Err(format!(
                    "a parameter in the {place}, which a tool can't set"
                ));
            }
            None => return Err(format!("the parameter {name} says nowhere where it goes")),
        }
        properties.insert(name, schema);
    }
    let mut body = false;
    if let Some(request) = operation.get("requestBody") {
        let content = request
            .get("content")
            .and_then(Value::as_object)
            .ok_or("a request body without content")?;
        let schema = content
            .get("application/json")
            .and_then(|json| json.get("schema"))
            .ok_or_else(|| {
                format!(
                    "a request body of {}, not JSON",
                    content.keys().cloned().collect::<Vec<_>>().join(", ")
                )
            })?;
        let mut schema = schema.clone();
        if let (Some(description), Some(object)) = (
            request.get("description").and_then(Value::as_str),
            schema.as_object_mut(),
        ) {
            object.insert("description".into(), description.into());
        }
        if request.get("required").and_then(Value::as_bool) == Some(true) {
            required.push("body".into());
        }
        properties.insert("body".into(), schema);
        body = true;
    }
    check_responses(operation)?;
    let mut input = Map::new();
    input.insert("type".into(), "object".into());
    input.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        input.insert("required".into(), Value::Array(required));
    }
    let mut input = Value::Object(input);
    let definitions = definitions(&input, schemas)?;
    rewrite_refs(&mut input);
    if !definitions.is_empty() {
        input
            .as_object_mut()
            .expect("an object")
            .insert("$defs".into(), Value::Object(definitions));
    }
    let Value::Object(input_schema) = input else {
        unreachable!("built as an object")
    };
    Ok(Operation {
        name: name.to_owned(),
        toolset,
        description,
        method: method.clone(),
        path: path.to_owned(),
        path_params,
        query_params,
        body,
        input_schema,
    })
}

/// The operation's description, or its summary, or failing those what its
/// success response is; then what its errors mean.
fn describe(operation: &Value, method: &Method, path: &str) -> Result<String, String> {
    let text = |key: &str| {
        operation
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let responses = operation
        .get("responses")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let success = responses
        .iter()
        .find(|(code, _)| code.starts_with('2'))
        .and_then(|(_, response)| response.get("description").and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let main = text("description")
        .or_else(|| text("summary"))
        .map(str::to_owned)
        .or_else(|| success.map(|success| format!("{method} {path}: {success}.")))
        .ok_or("no description, summary or success response description")?;
    let mut lines = vec![main];
    for (code, response) in &responses {
        if (code.starts_with('4') || code.starts_with('5'))
            && let Some(description) = response.get("description").and_then(Value::as_str)
        {
            lines.push(format!("{code}: {description}"));
        }
    }
    Ok(lines.join("\n"))
}

/// A tool returns JSON or text; other answers need `x-mcp` to say what
/// to do instead.
fn check_responses(operation: &Value) -> Result<(), String> {
    let responses = operation.get("responses").and_then(Value::as_object);
    for (code, response) in responses.into_iter().flatten() {
        if !code.starts_with('2') {
            continue;
        }
        let Some(content) = response.get("content").and_then(Value::as_object) else {
            continue;
        };
        let readable = content.keys().any(|kind| {
            kind == "application/json" || (kind.starts_with("text/") && kind != "text/event-stream")
        });
        if !readable {
            return Err(format!(
                "it answers {} only; skip it with `x-mcp` and a reason",
                content.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok(())
}

const PREFIX: &str = "#/components/schemas/";

/// The component schemas `value` refers to, directly or through others.
fn definitions(value: &Value, schemas: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut found = Map::new();
    let mut pending = Vec::new();
    references(value, &mut pending);
    while let Some(name) = pending.pop() {
        if found.contains_key(&name) {
            continue;
        }
        let schema = schemas
            .get(&name)
            .ok_or_else(|| format!("the schema {name} is referred to but not defined"))?;
        references(schema, &mut pending);
        let mut schema = schema.clone();
        rewrite_refs(&mut schema);
        found.insert(name, schema);
    }
    Ok(found)
}

fn references(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                match (key.as_str(), value) {
                    ("$ref", Value::String(target)) => {
                        if let Some(name) = target.strip_prefix(PREFIX) {
                            into.push(name.to_owned());
                        }
                    }
                    _ => references(value, into),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| references(item, into)),
        _ => {}
    }
}

fn rewrite_refs(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (key, value) in object.iter_mut() {
                match value {
                    Value::String(target) if key == "$ref" => {
                        if let Some(name) = target.strip_prefix(PREFIX) {
                            *target = format!("#/$defs/{name}");
                        }
                    }
                    _ => rewrite_refs(value),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(rewrite_refs),
        _ => {}
    }
}
