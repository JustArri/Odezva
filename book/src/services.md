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
[Solvers and capabilities](solvers/capabilities.md)), and reports how busy
it is at `/api/status`. Several job services can run side by side, each on
its own machine (see [below](#several-job-services)).

## The GUI

Connects to the editor and to each job service separately. It finds them
through `/config.json`, which `odezva-app` serves from its `--editor` and
`--runtime` options; by default each is the GUI's own host on its default
port. The dot in the top bar is green when every service is connected,
orange when some are unreachable and red when none is reachable.

## Several job services

Jobs can run on several machines, each with a job service of its own.
Give `odezva-app` one `--runtime` per service:

```sh
odezva-app --runtime http://compute-1:8082 --runtime http://compute-2:8082
```

The GUI shows the jobs of all of them in one list, and sends each run to
the connected service that hosts the setup's solver and is least busy, or
to the one picked from the menu beside **Run**. Results stay on the
service that ran the job, and the GUI fetches them from there. The
Settings page can add, remove and rename services in the browser, and
switch the run to ask every time.

Each job service tells how busy it is at `GET /api/status`: its name, its
worker slots, its running and queued jobs, and its machine's CPU cores,
load and free memory. A script choosing among services can use the same
figures. See the [design](design/job-services.md).

## Options

| Option | Programs | Meaning |
|---|---|---|
| `--bind <addr>` | all | Address and port to listen on |
| `--openapi <file>` | editor, runtime | Write the OpenAPI document and exit |
| `--workers <n>` | runtime | Jobs that run at once (default 1; solvers parallelise internally) |
| `--name <name>` | runtime | Its name in `/api/status` (default: the host name) |
| `--no-default-solvers` | runtime | Host only the solvers given with `--solver` and `--remote` |
| `--solver <command>` | runtime | Host a [solver program](#solver-programs)'s solvers, its arrays written into the job's directory; repeatable |
| `--remote <command>` | runtime | The same for a command that runs elsewhere, its arrays sent back inline; repeatable |
| `--editor <url>` | app | Where the GUI finds the project editor |
| `--runtime <url>` | app | A job service the GUI uses; repeatable |

## Solver programs

The job service links no solver. Each solver is a program of its own, and
each job runs in a process of it:

| Program | Solvers |
|---|---|
| `odezva-fdtd-1d` | `fdtd_1d` |
| `odezva-fdfd-1d` | `fdfd_1d` |

By default the job service hosts the first two from its own directory, so
build the whole workspace (`cargo build --workspace`, or `scripts/dev.sh`)
and they are found; a missing one is a warning at start. `--solver
<command>` adds a program, which may be any shell command line, so it can
carry options or live anywhere; one with a solver id already hosted
replaces it. `--remote <command>` does the same for a command that runs on
another machine:

```sh
odezva-runtime --remote "ssh compute-1 odezva-fdtd-1d"
```

Each job starts `<command> run` and talks to it over stdin and stdout, one
JSON value per line; nothing but the command has to reach the other
machine, so SSH's own keys and tunnels are the whole setup. The job service
still queues, stores and serves the jobs, and clients see no difference.

| Command | Reads | Writes |
|---|---|---|
| `<program> solvers` | – | the solvers' descriptions, as `GET /api/solvers` |
| `<program> meshers` | – | the meshers' descriptions, as `GET /api/meshers` |
| `<program> run [--data <dir>]` | a job spec line, then optionally `cancel` | events: `{"event":"progress","progress":…}`, then one of `finished` (with `results`), `stored` (with their index, given `--data`), `failed` (with `error`) or `cancelled` |
| `<program> mesh` | a job spec line | `{"mesh":…}` or `{"failed":"…"}` |

With `--data <dir>`, which the job service passes to programs on its own
machine, the arrays are written as `.npy` files under `dir`, the job's own
data directory, and only their index crosses the pipe. Without it, as over
`--remote`, results cross as JSON with every number exact. The end of a
program's input cancels its job as `cancel` does, so a job service that
stops, or a dropped SSH connection, leaves no job running. A solver that
crashes fails only its job.

A solver program in any language only has to speak this protocol; in
Rust, its `main` is one call to `odezva_solver::serve::main` with its
solvers. See the [design](design/solver-binaries.md).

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
