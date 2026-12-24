use crate::{
    backend::{Backend, BoxFuture, Response, content_type, request},
    bridge::{Bridge, INSTRUCTIONS, Service},
};
use http_body_util::BodyExt;
use hyper::Method;
use odezva_core::data::{
    domain::Face,
    excitation::ExcitationKind,
    material::MaterialId,
    node::NodeInput,
    object::{ObjectInput, Shape},
    output::OutputKind,
    setup::SolverSetup,
};
use rmcp::{
    ClientHandler, RoleClient, ServiceExt,
    model::{CallToolRequestParams, CallToolResult, ProgressNotificationParam},
    service::{NotificationContext, RunningService},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;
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

const HANDMADE: [&str; 5] = [
    "run_setup",
    "run_sweep",
    "run_optimization",
    "jobs_wait",
    "jobs_services",
];

/// Every operation of both services is a tool, or its handler says why
/// not: an endpoint added without thought for agents fails here.
#[test]
fn every_operation_is_a_tool_or_says_why_not() {
    let documents = [editor_document(), runtime_document()];
    let bridge = Bridge::new(
        vec![
            Service::editor(Arc::new(Nowhere)),
            Service::jobs(Arc::new(Nowhere)),
        ],
        &documents,
        None,
    )
    .unwrap_or_else(|errors| panic!("operations that can't be tools:\n{errors}"));
    let tools = bridge.tools();
    let generated = tools
        .iter()
        .filter(|tool| !HANDMADE.contains(&tool.name.as_ref()))
        .count();
    assert_eq!(generated + HANDMADE.len(), tools.len());
    let operations: usize = documents.iter().map(operation_count).sum();
    assert_eq!(generated + bridge.skipped().len(), operations);
    for skipped in bridge.skipped() {
        assert!(
            !skipped.reason.is_empty(),
            "{} is left out without a reason",
            skipped.name
        );
    }
    for tool in &tools {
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
    let names: Vec<_> = tools.iter().map(|tool| tool.name.to_string()).collect();
    for word in INSTRUCTIONS.split('`').skip(1).step_by(2) {
        let prefixed = ["editor_", "jobs_", "run_"]
            .iter()
            .any(|prefix| word.starts_with(prefix));
        if prefixed && !word.ends_with('_') {
            assert!(
                names.iter().any(|name| name == word),
                "the instructions name {word}"
            );
        }
    }
}

/// A job service in process, named `name`, with the time-domain test
/// solver, its jobs in a folder of their own.
fn job_service(name: &str) -> (Router, PathBuf, Arc<odezva_runtime::pool::JobManager>) {
    use odezva_runtime::{
        api::RuntimeState,
        jobs::{
            store::JobStore,
            test_solver::{TestKind, TestSolver},
        },
        pool::JobManager,
    };
    let root = std::env::temp_dir().join(format!(
        "odezva-mcp-{name}-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
    ));
    let (notifications, _) = broadcast::channel(256);
    let solver =
        TestSolver::new(TestKind::TimeDomain).with_step_delay(std::time::Duration::from_millis(2));
    let jobs = JobManager::start(
        JobStore::open(&root).unwrap(),
        vec![Arc::new(solver)],
        1,
        notifications.clone(),
    )
    .unwrap();
    let state = RuntimeState {
        stop: Default::default(),
        notifications,
        jobs: jobs.clone(),
        name: name.into(),
    };
    let router = Router {
        router: odezva_runtime::api::router().with_state(state),
        name: name.into(),
    };
    (router, root, jobs)
}

/// A client that keeps the progress it is sent.
#[derive(Clone, Default)]
struct Client {
    progress: Arc<Mutex<Vec<ProgressNotificationParam>>>,
}

impl ClientHandler for Client {
    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.progress.lock().unwrap().push(params);
    }
}

fn call(name: &str, arguments: Value) -> CallToolRequestParams {
    serde_json::from_value(json!({ "name": name, "arguments": arguments })).unwrap()
}

fn text(result: &CallToolResult) -> String {
    serde_json::to_value(result).unwrap()["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// Calls a tool that must succeed, and answers its JSON.
async fn ok(client: &RunningService<RoleClient, Client>, name: &str, arguments: Value) -> Value {
    let result = client.call_tool(call(name, arguments)).await.unwrap();
    assert_ne!(result.is_error, Some(true), "{name}: {}", text(&result));
    serde_json::from_str(&text(&result)).unwrap_or(Value::Null)
}

/// An agent's session against the editor and two job services, over MCP:
/// it builds a project, runs it on the least busy service, waits with
/// progress, follows a large answer's link, and reads errors and the book.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_builds_runs_and_reads_a_project() {
    let editor = Router {
        router: odezva_editor::api::router()
            .with_state(odezva_editor::app_state::AppState::new(Default::default())),
        name: "editor".into(),
    };
    let (alpha, alpha_root, alpha_jobs) = job_service("Alpha");
    let (beta, beta_root, beta_jobs) = job_service("Beta");
    let book = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../book/src"));
    let mut bridge = Bridge::connect(
        vec![
            Service::editor(Arc::new(editor)),
            Service::jobs(Arc::new(alpha)),
            Service::jobs(Arc::new(beta)),
        ],
        Some(book),
    )
    .await
    .unwrap();
    bridge.max_result = 2048;
    let count = bridge.tools().len();
    let (server, client) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move { bridge.serve(server).await.unwrap().waiting().await });
    let handler = Client::default();
    let client = handler.clone().serve(client).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), count);
    let wait = tools.iter().find(|tool| tool.name == "jobs_wait").unwrap();
    assert!(
        serde_json::to_string(&wait.input_schema)
            .unwrap()
            .contains("alpha")
    );

    // A slab between two ports, with S-parameters and a test-solver setup.
    let project = ok(
        &client,
        "editor_create_project",
        json!({ "body": {
            "name": "agent's slab",
            "frequencies_of_interest": { "start": "1", "end": "10" }
        }}),
    )
    .await["id"]
        .clone();
    let slab = NodeInput {
        tags: vec!["dielectric".into()],
        ..NodeInput::from(ObjectInput::new(
            "slab",
            MaterialId(0),
            Shape::interval("0", "5"),
        ))
    };
    ok(
        &client,
        "editor_create_node",
        json!({ "project_id": project, "body": slab }),
    )
    .await;
    for (name, face) in [("p1", Face::ZMin), ("p2", Face::ZMax)] {
        let body = json!({ "name": name, "kind": ExcitationKind::port(face) });
        ok(
            &client,
            "editor_create_excitation",
            json!({ "project_id": project, "body": body }),
        )
        .await;
    }
    let output = OutputKind::<String>::SParameters {
        ports: None,
        conversion: None,
    };
    ok(
        &client,
        "editor_create_output",
        json!({ "project_id": project, "body": { "name": "S", "kind": output } }),
    )
    .await;
    let setup = ok(
        &client,
        "editor_create_setup",
        json!({ "project_id": project, "body": {
            "name": "td", "setup": SolverSetup::new("test_time_domain")
        }}),
    )
    .await["id"]
        .clone();
    ok(
        &client,
        "editor_update_model",
        json!({ "project_id": project }),
    )
    .await;

    // Both services are idle: the first takes it.
    let run = ok(
        &client,
        "run_setup",
        json!({ "project_id": project, "setup_id": setup }),
    )
    .await;
    assert_eq!(run["service"], "alpha", "{run}");
    let job = run["job"]["id"].as_str().unwrap().to_owned();

    // Waiting, with a progress token for the notifications.
    let mut params = call("jobs_wait", json!({ "job_id": job }));
    let mut meta = rmcp::model::RequestMetaObject::default();
    meta.set_progress_token(serde_json::from_value(json!("wait-1")).unwrap());
    params.meta = Some(meta);
    let done = client.call_tool(params).await.unwrap();
    let done: Value = serde_json::from_str(&text(&done)).unwrap();
    assert_eq!(done["state"]["type"], "finished", "{done}");
    assert!(!handler.progress.lock().unwrap().is_empty());

    // Split on beta alone: its parts run there, joined there.
    let split = ok(
        &client,
        "run_setup",
        json!({ "project_id": project, "setup_id": setup, "split": ["beta"] }),
    )
    .await;
    assert_eq!(split["service"], "beta", "{split}");
    assert_eq!(
        split["job"]["parts"].as_array().unwrap().len(),
        1,
        "{split}"
    );
    let split_job = split["job"]["id"].as_str().unwrap().to_owned();
    let done = ok(&client, "jobs_wait", json!({ "job_id": split_job })).await;
    assert_eq!(done["state"]["type"], "finished", "{done}");
    // Over both, beta is called at the address this server knows; here a
    // name, not an http address, so it is refused.
    let refused = client
        .call_tool(call(
            "run_setup",
            json!({ "project_id": project, "setup_id": setup, "split": true, "service": "alpha" }),
        ))
        .await
        .unwrap();
    assert_eq!(refused.is_error, Some(true));
    assert!(
        text(&refused).contains("not a job service's address"),
        "{}",
        text(&refused)
    );

    // The job's own tools find it on alpha without being told.
    let results = client
        .call_tool(call("jobs_results", json!({ "job_id": job })))
        .await
        .unwrap();
    assert_ne!(results.is_error, Some(true), "{}", text(&results));

    // An answer past the limit comes as a link the agent can read.
    let schema = client
        .call_tool(call("editor_project_schema", json!({})))
        .await
        .unwrap();
    let link = serde_json::to_value(&schema).unwrap()["content"][1].clone();
    assert_eq!(link["type"], "resource_link", "{link}");
    let uri = link["uri"].as_str().unwrap();
    assert_eq!(uri, "odezva://editor/project-schema");
    let read = client
        .read_resource(serde_json::from_value(json!({ "uri": uri })).unwrap())
        .await
        .unwrap();
    let read = serde_json::to_value(&read).unwrap();
    assert!(read["contents"][0]["text"].as_str().unwrap().len() > 2048);

    // The resources: the schema, each service's solvers and the book.
    let resources = client.list_all_resources().await.unwrap();
    let uris: Vec<String> = resources
        .iter()
        .map(|resource| resource.uri.clone())
        .collect();
    for uri in [
        "odezva://editor/project-schema",
        "odezva://alpha/solvers",
        "odezva://beta/solvers",
        "odezva://book/mcp.md",
    ] {
        assert!(uris.iter().any(|known| known == uri), "{uri} in {uris:?}");
    }
    let page = client
        .read_resource(serde_json::from_value(json!({ "uri": "odezva://book/mcp.md" })).unwrap())
        .await
        .unwrap();
    assert!(
        serde_json::to_string(&page)
            .unwrap()
            .contains("Agents over MCP")
    );
    let outside = client
        .read_resource(
            serde_json::from_value(json!({ "uri": "odezva://book/../../Cargo.toml" })).unwrap(),
        )
        .await;
    assert!(outside.is_err());

    // Tags: listed, filtered by, and switched.
    let tags = ok(
        &client,
        "editor_geometry_tags",
        json!({ "project_id": project }),
    )
    .await;
    assert_eq!(tags[0]["tag"], "dielectric", "{tags}");
    let listed = ok(
        &client,
        "editor_list_geometry",
        json!({ "project_id": project, "tag": "dielectric" }),
    )
    .await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let changed = ok(
        &client,
        "editor_set_tag_enabled",
        json!({ "project_id": project, "body": { "tag": "dielectric", "enabled": false } }),
    )
    .await;
    assert_eq!(changed["nodes"][0]["enabled"], false, "{changed}");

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
        .call_tool(call("editor_project", json!({ "project": project })))
        .await
        .unwrap();
    assert_eq!(wrong.is_error, Some(true));
    assert!(text(&wrong).contains("project_id"), "{}", text(&wrong));
    // A job service that isn't there.
    let nowhere = client
        .call_tool(call("jobs_list_jobs", json!({ "service": "gamma" })))
        .await
        .unwrap();
    assert_eq!(nowhere.is_error, Some(true));
    assert!(text(&nowhere).contains("alpha, beta"), "{}", text(&nowhere));

    client.cancel().await.unwrap();
    for (jobs, root) in [(alpha_jobs, alpha_root), (beta_jobs, beta_root)] {
        jobs.stop();
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Toolsets are the operations' tags: choosing some keeps their tools
/// alone, and a name that isn't one lists those there are.
#[test]
fn toolsets_keep_their_tools_alone() {
    let documents = [editor_document(), runtime_document()];
    let services = || {
        vec![
            Service::editor(Arc::new(Nowhere)),
            Service::jobs(Arc::new(Nowhere)),
        ]
    };
    let mut bridge = Bridge::new(services(), &documents, None).unwrap();
    let all = bridge.tools().len();
    let error = bridge.select(&["geometri".into()]).unwrap_err();
    assert!(
        error.contains("geometry") && error.contains("jobs"),
        "{error}"
    );
    bridge
        .select(&["model".into(), "setups".into(), "jobs".into()])
        .unwrap();
    let names: Vec<String> = bridge
        .tools()
        .iter()
        .map(|tool| tool.name.to_string())
        .collect();
    assert!(names.len() < all);
    for name in [
        "editor_update_model",
        "editor_job_spec",
        "run_setup",
        "jobs_wait",
    ] {
        assert!(names.iter().any(|known| known == name), "{name}");
    }
    assert!(!names.iter().any(|name| name == "editor_edit_geometry"));
    let mut bridge = Bridge::new(services(), &documents, None).unwrap();
    bridge.select(&["geometry".into()]).unwrap();
    assert!(
        bridge
            .tools()
            .iter()
            .all(|tool| tool.name.starts_with("editor_"))
    );
}
