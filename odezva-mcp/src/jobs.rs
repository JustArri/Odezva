//! The tools no one operation covers, as they span services or wait:
//! running a setup or a sweep, waiting for a job, and listing the job
//! services. All
//! else belongs in a service's API, where it becomes a tool by itself.

use crate::bridge::{Bridge, compact, encode, failure, get_json, scalar, success};
use hyper::Method;
use rmcp::{
    Peer, RoleServer,
    model::{CallToolResult, ProgressNotificationParam, ProgressToken, Tool},
};
use serde_json::{Map, Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// What `jobs_wait` reports progress through, from the call's request.
#[derive(Clone)]
pub struct Waiting {
    pub peer: Peer<RoleServer>,
    pub token: Option<ProgressToken>,
    pub cancel: CancellationToken,
}

/// How long `jobs_wait` waits by default, and at most, in seconds.
const WAIT: u64 = 600;
const MAX_WAIT: u64 = 3600;

/// How often a waited job is asked how it is going.
const POLL: Duration = Duration::from_millis(500);

/// The tools, for the services there are: `names` lists the job services
/// when there are several to choose from.
pub fn tools(editor: bool, jobs: bool, names: Option<&[String]>) -> Vec<Tool> {
    let mut tools = Vec::new();
    if !jobs {
        return tools;
    }
    let service = |default: &str| {
        names.map(|names| {
            json!({
                "type": "string",
                "enum": names,
                "description": format!("The job service; by default {default}."),
            })
        })
    };
    let mut add = |name: &str,
                   description: &str,
                   properties: Value,
                   required: &[&str],
                   read_only: bool,
                   service: Option<Value>| {
        let mut properties = properties;
        if let Some(service) = service {
            properties["service"] = service;
        }
        tools.push(
            serde_json::from_value(json!({
                "name": name,
                "description": description,
                "inputSchema": { "type": "object", "properties": properties, "required": required },
                "annotations": {
                    "readOnlyHint": read_only,
                    "destructiveHint": false,
                    "idempotentHint": read_only,
                    "openWorldHint": false,
                },
            }))
            .expect("a valid tool"),
        );
    };
    if editor {
        add(
            "run_setup",
            "Runs a setup of an open project: takes its job spec from the editor and \
             submits it to a job service, the least busy unless `service` names one. \
             Answers the queued job and its service. Update the model first: a setup whose \
             model has issues is refused, with them. With `split`, the setup's excitations \
             are divided into parts, each a job of its own, run by the workers of several job \
             services at once and joined into one split job on the service that takes it; \
             wait for that job. A setup that solves its excitations together cannot be split \
             by runs. With `split_by: \"band\"` each part instead runs every excitation over a \
             slice of the frequency points, its pulse and a Bloch-periodic run's angle following \
             the slice, and the split job joins the spectra slice after slice. A job \
             service starts queued jobs by `priority`, then in the order submitted, each \
             when its CPU cores, GPU and memory are free; a queued job's `queue` tells its \
             place and what it waits for.",
            json!({
                "project_id": { "type": "string", "description": "The open project's id." },
                "setup_id": { "type": "integer", "minimum": 0, "description": "The setup's id." },
                "split": {
                    "description": "Split the job: `true` over every job service, or the \
                        names of the job services that run its parts. The split job stays on \
                        `service`, by default the first named or the least busy; the services \
                        call each other at the addresses this server knows them by.",
                    "oneOf": [
                        { "type": "boolean" },
                        { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    ],
                },
                "split_by": {
                    "type": "string",
                    "enum": ["runs", "band"],
                    "description": "What the parts divide: `runs` (the default), the setup's \
                        excitations; or `band`, the frequency points, at least two a part, for \
                        an oblique plane wave across periodic faces that keeps its angle per \
                        slice, or to share one run's band among GPUs.",
                },
                "priority": {
                    "type": "integer",
                    "description": "Where the job goes in the job service's queue: higher \
                        first, 0 by default.",
                },
            }),
            &["project_id", "setup_id"],
            false,
            service("the least busy one"),
        );
        add(
            "run_sweep",
            "Runs a parameter sweep of an open project: takes its sweep spec from the \
             editor (the setup's job spec and every point's parameter values) and submits it \
             to a job service, the least busy unless `service` names one, as a sweep job \
             whose points are jobs of their own. Answers the queued sweep job and its \
             service; wait for it. A point whose values make the model invalid fails alone, \
             named in the results' warnings. Each result of the sweep job names its `point`, \
             an index into the results' `points`; give `point` to network, Touchstone and VTK \
             exports. With `split_points`, each point is a split job of its own whose parts \
             go to the workers `spread` names.",
            json!({
                "project_id": { "type": "string", "description": "The open project's id." },
                "sweep_id": { "type": "integer", "minimum": 0, "description": "The sweep's id." },
                "spread": {
                    "description": "Run the points on the workers of several job services: \
                        `true` for every job service, or the names of those that run them. \
                        By default the sweep job's own service runs them all. The sweep job \
                        stays on `service`, by default the first named or the least busy.",
                    "oneOf": [
                        { "type": "boolean" },
                        { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    ],
                },
                "split_points": {
                    "type": "object",
                    "description": "Split each point as `run_setup`'s `split` does: by `runs` \
                        (the default) or `band`, into at most `parts` parts (by default one per \
                        worker).",
                    "properties": {
                        "by": { "type": "string", "enum": ["runs", "band"] },
                        "parts": { "type": "integer", "minimum": 1 },
                    },
                },
            }),
            &["project_id", "sweep_id"],
            false,
            service("the least busy one"),
        );
        add(
            "run_optimization",
            "Runs an optimization of an open project: takes its study spec from the editor \
             (the setup's job spec, its goals in Hz, its budget and search) and starts a study \
             on a job service, the least busy unless `service` names one. Answers the study's \
             job and its service. With drive `auto` its algorithm runs the points by itself; \
             wait for the job, then read the record with the study tool (`best`, every point's \
             values, goal values and cost). With `assisted`, each batch the algorithm proposes \
             (`proposal` in the record) waits for the approve tool, as it is or changed; with \
             `external`, choose the points with the evaluate tool. Points whose goals need \
             `told` values, or with no goals their cost, wait for the tell tool. The study \
             finishes once its budget is spent or its algorithm has converged, or when closed.",
            json!({
                "project_id": { "type": "string", "description": "The open project's id." },
                "optimization_id": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "The optimization's id.",
                },
                "spread": {
                    "description": "Run the points on the workers of several job services: \
                        `true` for every job service, or the names of those that run them. \
                        By default the study's own service runs them all. The study stays on \
                        `service`, by default the first named or the least busy.",
                    "oneOf": [
                        { "type": "boolean" },
                        { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    ],
                },
            }),
            &["project_id", "optimization_id"],
            false,
            service("the least busy one"),
        );
    }
    add(
        "jobs_wait",
        "Waits until a job has finished, failed or been cancelled, at most `timeout` \
         seconds, and answers the job. Progress comes as MCP progress notifications \
         meanwhile. If time runs out it answers the job as it is, with `timed_out`; \
         call it again to wait longer.",
        json!({
            "job_id": { "type": "string", "description": "The job's id." },
            "timeout": {
                "type": "integer",
                "minimum": 1,
                "maximum": MAX_WAIT,
                "description": format!("Seconds to wait at most; {WAIT} by default."),
            },
        }),
        &["job_id"],
        true,
        service("the job's own"),
    );
    add(
        "jobs_services",
        "Lists the job services: each one's name, address and status, with its queue and \
         its machine's load, or why it doesn't answer.",
        json!({}),
        &[],
        true,
        None,
    );
    tools
}

pub async fn call(
    bridge: &Bridge,
    name: &str,
    arguments: Map<String, Value>,
    waiting: Option<Waiting>,
) -> CallToolResult {
    let outcome = match name {
        "run_setup" => run_setup(bridge, arguments).await,
        "run_sweep" => run_spread(bridge, arguments, &SWEEP).await,
        "run_optimization" => run_spread(bridge, arguments, &OPTIMIZATION).await,
        "jobs_wait" => wait(bridge, arguments, waiting).await,
        "jobs_services" => Ok(services(bridge).await),
        _ => Err(format!("there is no tool {name}")),
    };
    outcome.unwrap_or_else(failure)
}

fn argument<'a>(arguments: &'a Map<String, Value>, name: &str) -> Result<&'a Value, String> {
    arguments
        .get(name)
        .filter(|value| !value.is_null())
        .ok_or_else(|| format!("the argument `{name}` is required"))
}

async fn run_setup(
    bridge: &Bridge,
    arguments: Map<String, Value>,
) -> Result<CallToolResult, String> {
    let editor = bridge.editor().ok_or("there is no project editor")?;
    let project = scalar("project_id", argument(&arguments, "project_id")?)?;
    let setup = scalar("setup_id", argument(&arguments, "setup_id")?)?;
    let uri = format!(
        "/api/projects/{}/setups/{}/job-spec",
        encode(&project),
        encode(&setup)
    );
    let spec = bridge.services[editor]
        .backend
        .send(Method::GET, uri.clone(), None)
        .await?;
    if spec.status != 200 {
        return Ok(bridge.answer(editor, &uri, spec));
    }
    // The job services that run the parts, if split.
    let split: Option<Vec<usize>> = match arguments.get("split") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(bridge.job_services().map(|(index, _)| index).collect()),
        Some(Value::Array(names)) if !names.is_empty() => Some(
            names
                .iter()
                .map(|name| bridge.named(name))
                .collect::<Result<_, _>>()?,
        ),
        Some(_) => return Err("`split` is true or a list of job services".into()),
    };
    let service = match (
        arguments.get("service").filter(|name| !name.is_null()),
        &split,
    ) {
        (Some(name), _) => bridge.named(name)?,
        (None, Some(services)) if arguments.get("split").is_some_and(Value::is_array) => {
            services[0]
        }
        (None, _) => bridge.least_busy().await?,
    };
    let mut spec: Value = serde_json::from_slice(&spec.body).map_err(|error| error.to_string())?;
    match arguments.get("priority") {
        None | Some(Value::Null) => {}
        Some(priority) if priority.is_i64() => spec["priority"] = priority.clone(),
        Some(_) => return Err("`priority` is an integer".into()),
    }
    let (uri, body) = match &split {
        None => ("/api/jobs", spec.to_string().into_bytes()),
        Some(services) => {
            let services: Vec<String> = services
                .iter()
                .map(|&index| match index == service {
                    true => "here".to_owned(),
                    false => bridge.services[index].backend.address().to_owned(),
                })
                .collect();
            let by = arguments
                .get("split_by")
                .and_then(Value::as_str)
                .unwrap_or("runs");
            let body = json!({ "spec": spec, "services": services, "by": by });
            ("/api/jobs/split", body.to_string().into_bytes())
        }
    };
    let response = bridge.services[service]
        .backend
        .send(Method::POST, uri.into(), Some(body))
        .await?;
    bridge.remember(service, &response);
    if !(200..300).contains(&response.status) {
        return Ok(bridge.answer(service, uri, response));
    }
    let job: Value = serde_json::from_slice(&response.body).map_err(|error| error.to_string())?;
    Ok(success(
        json!({ "service": bridge.services[service].name, "job": job }).to_string(),
    ))
}

/// A run whose points may spread over job services: where the editor
/// gives its spec and where a job service takes it.
struct Spread {
    /// The argument naming the entity.
    id: &'static str,
    /// The entity's collection in the editor's paths.
    collection: &'static str,
    /// The editor's path below the entity that gives the spec.
    spec: &'static str,
    /// The spec's field in the job service's request.
    field: &'static str,
    /// The job service's path that takes the request.
    runs: &'static str,
}

const SWEEP: Spread = Spread {
    id: "sweep_id",
    collection: "sweeps",
    spec: "sweep-spec",
    field: "sweep",
    runs: "/api/jobs/sweep",
};

const OPTIMIZATION: Spread = Spread {
    id: "optimization_id",
    collection: "optimizations",
    spec: "study-spec",
    field: "study",
    runs: "/api/jobs/study",
};

async fn run_spread(
    bridge: &Bridge,
    arguments: Map<String, Value>,
    kind: &Spread,
) -> Result<CallToolResult, String> {
    let editor = bridge.editor().ok_or("there is no project editor")?;
    let project = scalar("project_id", argument(&arguments, "project_id")?)?;
    let entity = scalar(kind.id, argument(&arguments, kind.id)?)?;
    let uri = format!(
        "/api/projects/{}/{}/{}/{}",
        encode(&project),
        kind.collection,
        encode(&entity),
        kind.spec
    );
    let spec = bridge.services[editor]
        .backend
        .send(Method::GET, uri.clone(), None)
        .await?;
    if spec.status != 200 {
        return Ok(bridge.answer(editor, &uri, spec));
    }
    let spread: Vec<usize> = match arguments.get("spread") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Vec::new(),
        Some(Value::Bool(true)) => bridge.job_services().map(|(index, _)| index).collect(),
        Some(Value::Array(names)) if !names.is_empty() => names
            .iter()
            .map(|name| bridge.named(name))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`spread` is true or a list of job services".into()),
    };
    let service = match arguments.get("service").filter(|name| !name.is_null()) {
        Some(name) => bridge.named(name)?,
        None if arguments.get("spread").is_some_and(Value::is_array) => spread[0],
        None => bridge.least_busy().await?,
    };
    let spec: Value = serde_json::from_slice(&spec.body).map_err(|error| error.to_string())?;
    let services: Vec<String> = spread
        .iter()
        .map(|&index| match index == service {
            true => "here".to_owned(),
            false => bridge.services[index].backend.address().to_owned(),
        })
        .collect();
    let uri = kind.runs;
    let mut body = json!({ kind.field: spec, "services": services });
    if let Some(split) = arguments
        .get("split_points")
        .filter(|split| kind.id == SWEEP.id && !split.is_null())
    {
        body["split"] = split.clone();
    }
    let response = bridge.services[service]
        .backend
        .send(
            Method::POST,
            uri.into(),
            Some(body.to_string().into_bytes()),
        )
        .await?;
    bridge.remember(service, &response);
    if !(200..300).contains(&response.status) {
        return Ok(bridge.answer(service, uri, response));
    }
    let job: Value = serde_json::from_slice(&response.body).map_err(|error| error.to_string())?;
    Ok(success(
        json!({ "service": bridge.services[service].name, "job": job }).to_string(),
    ))
}

async fn wait(
    bridge: &Bridge,
    arguments: Map<String, Value>,
    waiting: Option<Waiting>,
) -> Result<CallToolResult, String> {
    let job = scalar("job_id", argument(&arguments, "job_id")?)?;
    let timeout = arguments
        .get("timeout")
        .and_then(Value::as_u64)
        .unwrap_or(WAIT)
        .clamp(1, MAX_WAIT);
    let service = match arguments.get("service").filter(|name| !name.is_null()) {
        Some(name) => bridge.named(name)?,
        None => bridge.locate(&job).await?,
    };
    let backend = bridge.services[service].backend.as_ref();
    let uri = format!("/api/jobs/{}", encode(&job));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    let mut reported = 0.0;
    loop {
        let response = backend.send(Method::GET, uri.clone(), None).await?;
        if response.status != 200 {
            return Ok(bridge.answer(service, &uri, response));
        }
        let state: Value =
            serde_json::from_slice(&response.body).map_err(|error| error.to_string())?;
        let kind = state["state"]["type"].as_str().unwrap_or_default();
        if matches!(kind, "finished" | "failed" | "cancelled") {
            return Ok(success(compact(
                "application/json",
                String::from_utf8_lossy(&response.body).into_owned(),
            )));
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(success(
                json!({ "timed_out": true, "job": state }).to_string(),
            ));
        }
        if let Some(waiting) = &waiting {
            if let Some(token) = &waiting.token {
                let progress = &state["state"]["progress"];
                // Progress only rises: the fraction where the solver gives
                // one, else a count of reports.
                let (value, total) = match progress["fraction"].as_f64() {
                    Some(fraction) => (fraction.max(reported), Some(1.0)),
                    None => (reported + 1.0, None),
                };
                reported = value;
                let message = progress["message"]
                    .as_str()
                    .filter(|message| !message.is_empty())
                    .unwrap_or(kind)
                    .to_owned();
                let mut params: ProgressNotificationParam = serde_json::from_value(json!({
                    "progressToken": token,
                    "progress": value,
                }))
                .expect("valid progress");
                params.total = total;
                params.message = Some(message);
                let _ = waiting.peer.notify_progress(params).await;
            }
            tokio::select! {
                _ = tokio::time::sleep(POLL) => {}
                _ = waiting.cancel.cancelled() => return Err("the wait was cancelled".into()),
            }
        } else {
            tokio::time::sleep(POLL).await;
        }
    }
}

async fn services(bridge: &Bridge) -> CallToolResult {
    let mut list = Vec::new();
    for (_, service) in bridge.job_services() {
        let status = get_json(service.backend.as_ref(), "/api/status").await;
        list.push(match status {
            Ok(status) => json!({
                "name": service.name,
                "address": service.backend.address(),
                "status": status,
            }),
            Err(error) => json!({
                "name": service.name,
                "address": service.backend.address(),
                "error": error,
            }),
        });
    }
    success(Value::Array(list).to_string())
}
