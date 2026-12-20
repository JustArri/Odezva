# Agents over MCP

`odezva-mcp` lets an agent that speaks the Model Context Protocol, such as
Claude Code or Claude Desktop, use Odezva. It is a client like the GUI:
it runs beside the project editor and one or more job services and
turns their operations into tools ([design](design/mcp-service.md)).

```
odezva-mcp --editor http://127.0.0.1:8081 --runtime http://127.0.0.1:8082
```

The addresses above are the defaults. Give `--runtime` once per job
service to use several. The agent starts `odezva-mcp` itself and talks to
it over stdio; with Claude Code:

```bash
claude mcp add odezva -- odezva-mcp --editor http://127.0.0.1:8081 --runtime http://127.0.0.1:8082
```

## The tools

Every operation of the two APIs is a tool, named by its service and its
operation: `editor_` for the project editor, `jobs_` for the job service,
such as `editor_create_excitation` or `jobs_submit_job`. A tool's
description and arguments are those of the operation in the API's docs
(`/api/docs` on each service). Its arguments are the operation's path and
query parameters by name, and its request body as `body`.

`odezva-mcp --list-tools` lists them, with the few left out and why: the
event streams, which a call can't return, and VTK files, which are
binary.

A few tools are not one operation, as they span services or wait:

- `run_setup` runs a setup of an open project on the least busy job
  service, or the one its `service` names, and answers the job and the
  service. With `split` (`true`, or the names of job services) it runs as
  a [split job](jobs.md#split-jobs): its excitations in parts on the
  services' workers at once, joined into one job to wait for. The
  services call each other at the addresses this server knows them by,
  so give it addresses they can reach.
- `jobs_wait` waits for a job to end, ten minutes at most by default
  (`timeout`, in seconds, up to an hour), sending progress meanwhile. If
  time runs out it answers the job as it is, with `timed_out`.
- `jobs_services` lists the job services, with their queues and load.

A run takes four calls:

1. `editor_update_model` rebuilds the project's model; its answer lists
   any issues.
2. `run_setup` queues a setup.
3. `jobs_wait` waits for it.
4. `jobs_results` lists what it made, and the `jobs_` array tools read it.

With several job services, the `jobs_` tools take a `service` argument,
the service's own name made lowercase, such as `alpha`. Without it a tool
goes to the service its job is on, a new job to the least busy one.

## Resources

- `odezva://editor/project-schema`: the project file's JSON Schema.
- `odezva://{service}/solvers`: a job service's solvers, with their
  settings and capabilities.
- `odezva://book/{page}`: this book's pages, such as
  `odezva://book/project/excitations.md`. `--book` points at the book's
  `src` folder; by default it is the one `odezva-mcp` was built beside.

## What comes back

- A tool's answer is the service's JSON, compacted, or its text.
- An error is the service's status and message, such as `HTTP 404:
  project is not open`, so the agent sees why.
- An answer over 64 KiB comes as its size and a link to read it as a
  resource, `odezva://{service}/{path}`. Asking for less is usually
  better, such as an array's frames with `start` and `count`.
- A service that doesn't answer when `odezva-mcp` starts is left out, with
  a warning on stderr; restart `odezva-mcp` once it runs.

## Toolsets

The tool list is large, about 250 KiB, as each tool carries the schemas of
what it takes: geometry's alone take a third of it. Agents that load
tools when they need them, as Claude Code does when there are many,
handle that well. For others, `--toolsets` serves only some, by the
section of the API docs their operations are in:

| Toolset | Size | What |
|---|---|---|
| `projects` | 19 KiB | open, save, name and rescale projects; folders |
| `parameters` | 4 KiB | parameters |
| `materials` | 20 KiB | materials |
| `domain` | 3 KiB | the domain |
| `geometry` | 88 KiB | the geometry tree, imports |
| `elements` | 25 KiB | lumped elements and wires |
| `signals` | 8 KiB | signals |
| `excitations` | 26 KiB | ports and sources |
| `outputs` | 20 KiB | outputs |
| `setups` | 12 KiB | setups and job specs |
| `model` | 3 KiB | the model and its issues |
| `jobs` | 21 KiB | jobs and results, with `run_setup`, `jobs_wait` and `jobs_services` |
| `service` | 3 KiB | versions, solvers, meshers, the project schema |

To run and read projects an agent has built elsewhere, 55 KiB do:

```
odezva-mcp --toolsets projects,model,setups,jobs
```

`odezva-mcp --list-tools` lists the toolsets with their tools and sizes.
