use crate::{
    backend::{Backend, BoxFuture, Response, content_type, request},
    bridge::{Bridge, INSTRUCTIONS, Service},
};
use http_body_util::BodyExt;
use hyper::Method;
use rmcp::{ServiceExt, model::CallToolRequestParams};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt as _;

/// A service's router, called in process.
struct Router {
    router: axum::Router,
    name: String,
}

impl Backend for Router {
    fn send(
        &self,
        method: Method,
        uri: String,
        body: Option<Vec<u8>>,
    ) -> BoxFuture<'_, Result<Response, String>> {
        Box::pin(async move {
            let request = request(method, uri, body)?.map(axum::body::Body::new);
            let response = self
                .router
                .clone()
                .oneshot(request)
                .await
                .unwrap_or_else(|never| match never {});
            let status = response.status().as_u16();
            let content_type = content_type(response.headers());
            let body = response
                .into_body()
                .collect()
                .await
                .map_err(|error| error.to_string())?
                .to_bytes();
            Ok(Response {
                status,
                content_type,
                body,
            })
        })
    }

    fn address(&self) -> &str {
        &self.name
    }
}

/// A backend for a service whose document alone is used.
struct Nowhere;

impl Backend for Nowhere {
    fn send(
        &self,
        _: Method,
        _: String,
        _: Option<Vec<u8>>,
    ) -> BoxFuture<'_, Result<Response, String>> {
        Box::pin(async { Err("nowhere".to_owned()) })
    }

    fn address(&self) -> &str {
        "nowhere"
    }
}

fn editor_document() -> Value {
    serde_json::to_value(odezva_editor::api::api_router().into_openapi()).unwrap()
}

fn runtime_document() -> Value {
    serde_json::to_value(odezva_runtime::api::api_router().into_openapi()).unwrap()
}

fn operation_count(document: &Value) -> usize {
    document["paths"]
        .as_object()
        .unwrap()
        .values()
        .map(|item| {
            item.as_object()
                .unwrap()
                .keys()
                .filter(|method| {
                    ["get", "post", "put", "patch", "delete"].contains(&method.as_str())
                })
                .count()
        })
        .sum()
}

fn service(prefix: &str, backend: impl Backend + 'static) -> Service {
    Service {
        prefix: prefix.into(),
        backend: Arc::new(backend),
    }
}

/// Every operation of both services is a tool, or its handler says why
/// not: an endpoint added without thought for agents fails here.
#[test]
fn every_operation_is_a_tool_or_says_why_not() {
    let documents = [editor_document(), runtime_document()];
    let bridge = Bridge::new(
        vec![service("editor_", Nowhere), service("jobs_", Nowhere)],
        &documents,
    )
    .unwrap_or_else(|errors| panic!("operations that can't be tools:\n{errors}"));
    let operations: usize = documents.iter().map(operation_count).sum();
    assert_eq!(bridge.tools().len() + bridge.skipped().len(), operations);
    for skipped in bridge.skipped() {
        assert!(
            !skipped.reason.is_empty(),
            "{} is left out without a reason",
            skipped.name
        );
    }
    for tool in bridge.tools() {
        assert!(
            tool.description
                .as_deref()
                .is_some_and(|text| !text.is_empty()),
            "{}",
            tool.name
        );
        let schema = serde_json::to_string(&tool.input_schema).unwrap();
        assert!(
            !schema.contains("#/components/"),
            "{} keeps a reference out of its schema",
            tool.name
        );
    }
    // The tools the instructions name exist.
    let names: Vec<_> = bridge
        .tools()
        .iter()
        .map(|tool| tool.name.to_string())
        .collect();
    for word in INSTRUCTIONS.split('`').skip(1).step_by(2) {
        let prefixed = word.starts_with("editor_") || word.starts_with("jobs_");
        if prefixed && !word.ends_with('_') {
            assert!(
                names.iter().any(|name| name == word),
                "the instructions name {word}"
            );
        }
    }
}

fn call(name: &str, arguments: Value) -> CallToolRequestParams {
    serde_json::from_value(json!({ "name": name, "arguments": arguments })).unwrap()
}

fn text(result: &rmcp::model::CallToolResult) -> String {
    serde_json::to_value(result).unwrap()["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// An agent's session against the editor, over MCP: the tools it lists,
/// a project it creates, and errors it reads.
#[tokio::test]
async fn an_agent_creates_a_project_and_reads_errors() {
    let editor = Router {
        router: odezva_editor::api::router()
            .with_state(odezva_editor::app_state::AppState::new(Default::default())),
        name: "editor".into(),
    };
    let bridge = Bridge::connect(vec![service("editor_", editor)])
        .await
        .unwrap();
    let count = bridge.tools().len();
    let (server, client) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move { bridge.serve(server).await.unwrap().waiting().await });
    let client = ().serve(client).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), count);
    let create = tools
        .iter()
        .find(|tool| tool.name == "editor_create_project")
        .unwrap();
    assert!(create.input_schema.contains_key("$defs"));

    let created = client
        .call_tool(call(
            "editor_create_project",
            json!({ "body": {
                "name": "agent's line",
                "frequencies_of_interest": { "start": "1", "end": "2" }
            }}),
        ))
        .await
        .unwrap();
    assert_ne!(created.is_error, Some(true), "{}", text(&created));
    let id = serde_json::from_str::<Value>(&text(&created)).unwrap()["id"].clone();

    let project = client
        .call_tool(call("editor_project", json!({ "project_id": id })))
        .await
        .unwrap();
    assert!(
        text(&project).contains("agent's line"),
        "{}",
        text(&project)
    );

    // The service's own message, with its status.
    let missing = client
        .call_tool(call(
            "editor_project",
            json!({ "project_id": "00000000-0000-0000-0000-000000000000" }),
        ))
        .await
        .unwrap();
    assert_eq!(missing.is_error, Some(true));
    assert!(text(&missing).starts_with("HTTP 404"), "{}", text(&missing));

    // An argument the operation doesn't take, named with those it does.
    let wrong = client
        .call_tool(call("editor_project", json!({ "project": id })))
        .await
        .unwrap();
    assert_eq!(wrong.is_error, Some(true));
    assert!(text(&wrong).contains("project_id"), "{}", text(&wrong));

    client.cancel().await.unwrap();
}
