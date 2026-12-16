# Services and ports

Odezva is split into two independent services and a GUI:

```
        GUI (odezva-app), MCP, scripts
        ┌─────────────┴──────────────┐
        │ projects       JobSpec ──▶ │ jobs, results
        ▼                            ▼
┌─────────────────┐          ┌─────────────────┐
│ odezva-editor   │          │ odezva-runtime  │
│ projects, model │          │ queue, workers  │
│ files, issues   │          │ solvers, results│
└─────────────────┘          └─────────────────┘
```

| Program | Default port | Role |
|---|---|---|
| `odezva-editor` | 8081 | The project editor: opens, edits, checks and saves projects |
| `odezva-runtime` | 8082 | The job service: hosts the solvers, queues and runs jobs, keeps results |
| `odezva-app` | 8080 | The GUI: serves the web front end, nothing else |

## The project editor

Holds the open projects in memory and saves them as files. Every edit goes
through its API, and every change is announced as an event, so several
clients (the GUI, a script, an agent) can edit the same project and see each
other's changes.

It never talks to the job service. When you run a setup, it hands out a
**job spec**: a self-contained copy of the project plus the setup to run.

## The job service

Runs whatever job specs it is sent, from any client. It checks each spec
itself (it trusts no client), queues it, runs it on a worker with the
matching solver, and keeps the job and its results on disk. It knows nothing
about open projects; it could run on another machine.

It also lists the solvers it hosts, with what each supports (see
[Solvers and capabilities](solvers/capabilities.md)).

## The GUI

Connects to both services separately. It finds them through `/config.json`,
which `odezva-app` serves from its `--editor` and `--runtime` options; by
default each is the GUI's own host on its default port. The dot in the top
bar is green when both services are connected, orange when one is
unreachable and red when neither is.

## Options

| Option | Programs | Meaning |
|---|---|---|
| `--bind <addr>` | all | Address and port to listen on |
| `--openapi <file>` | editor, runtime | Write the OpenAPI document and exit |
| `--workers <n>` | runtime | Jobs that run at once (default 1; solvers parallelise internally) |
| `--test-solver` | runtime, worker | Also host the two [test solvers](solvers/test-solver.md) |
| `--test-solver-step-ms <ms>` | runtime, worker | Slow the test solver down |
| `--remote <command>` | runtime | Host a [worker](#workers) command's solvers, each job in a process of its own; repeatable |
| `--editor <url>`, `--runtime <url>` | app | Where the GUI finds the services |

## Workers

`odezva-worker` runs jobs in a process of its own, on this machine or
another. The job service hosts its solvers with `--remote <command>`, where
the command is any shell command line that starts one:

```sh
odezva-runtime --remote "ssh compute-1 odezva-worker"
```

Each job then starts `<command> run` and talks to it over stdin and stdout,
one JSON value per line; nothing but the command has to reach the other
machine, so SSH's own keys and tunnels are the whole setup. A solver the
worker has replaces a built-in one with the same id, so jobs of that solver
run there; the job service still queues, stores and serves them, and
clients see no difference.

| Command | Reads | Writes |
|---|---|---|
| `odezva-worker solvers` | – | the solvers' descriptions, as `GET /api/solvers` |
| `odezva-worker meshers` | – | the meshers' descriptions, as `GET /api/meshers` |
| `odezva-worker run` | a job spec line, then optionally `cancel` | events: `{"event":"progress","progress":…}`, then one of `finished` (with `results`), `failed` (with `error`) or `cancelled` |
| `odezva-worker mesh` | a job spec line | `{"mesh":…}` or `{"failed":"…"}` |

The end of a worker's input cancels its job as `cancel` does, so a job
service that stops, or a dropped SSH connection, leaves no job running.
Results cross the pipe as JSON with every number exact.

## Events

Each service has an event stream at `/api/events` (server-sent events). The
editor sends a `ProjectChange` for every edit, carrying the changed data;
the job service sends `Job` on every state change, `JobProgress` while a job
runs and `JobDeleted`. When a client reconnects, it should refetch what it
shows, as it may have missed events.

## Data on disk

Projects are saved in `~/.local/share/odezva/projects`, jobs and their
results in `~/.local/share/odezva/jobs` (on Linux; the platform's data
directory elsewhere).
