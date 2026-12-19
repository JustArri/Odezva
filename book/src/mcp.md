# Agents over MCP

`odezva-mcp` lets an agent that speaks the Model Context Protocol, such as
Claude Code or Claude Desktop, use Odezva. It is a client like the GUI:
it runs beside the project editor and a job service and turns their
operations into tools ([design](design/mcp-service.md)).

```
odezva-mcp --editor http://127.0.0.1:8081 --runtime http://127.0.0.1:8082
```

The addresses above are the defaults. The agent starts `odezva-mcp` itself
and talks to it over stdio; with Claude Code:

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

A run takes four calls:

1. `editor_update_model` rebuilds the project's model; its answer lists
   any issues.
2. `editor_job_spec` gives a setup's job spec.
3. `jobs_submit_job` queues it, with the spec as `body`.
4. `jobs_job` tells how it's going, and `jobs_results` lists what it made.

## What comes back

- A tool's answer is the service's JSON, compacted, or its text.
- An error is the service's status and message, such as `HTTP 404:
  project is not open`, so the agent sees why.
- An answer over 64 KiB is refused with its size: ask for less, such as an
  array's frames with `start` and `count`.
- A service that doesn't answer when `odezva-mcp` starts is left out, with
  a warning on stderr; restart `odezva-mcp` once it runs.

The tool list is large, about 260 KiB: geometry's schemas alone take a
third of it. Agents that load tools when they need them, as Claude Code
does when there are many, handle that well.
