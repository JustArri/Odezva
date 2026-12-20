# The MCP service

Status: proposed on 2026-12-20; phases 1 and 2, and toolsets, built the same day.

Agents and scripts are Odezva's main users. The editor's and the job
services' HTTP APIs already serve them, but an agent that speaks the Model
Context Protocol wants tools: named operations with a description and a
JSON Schema for their arguments. `odezva-mcp` gives it those tools. It is a
client beside the GUI and drives the editor and the job services over
their APIs, as the GUI does.

The aim is that **adding or changing an endpoint needs no MCP work**. The
tools are not written by hand. They are generated from the services' own
OpenAPI documents, which the services already derive from their handlers.
A test fails when an endpoint can't become a tool and says nothing about
why.

```
     agent (Claude Code, Claude Desktop, …)
                    │ MCP: stdio or HTTP
                    ▼
               odezva-mcp
        ┌───────────┼─────────────┐
        ▼ HTTP      ▼ HTTP        ▼ HTTP
     editor    job service    job service
```

## Tools from the OpenAPI documents

At startup `odezva-mcp` fetches `GET /api/openapi.json`, which both
services already serve, from the editor and from each job service. Each
operation becomes one tool:

| Tool part | From |
|---|---|
| Name | The service's prefix and the operation id: `editor_create_excitation`, `jobs_job` |
| Description | The operation's description, then its error responses: "400: Empty or duplicate name, unknown signal, …" |
| Input schema | One object: the path parameters, the query parameters and the request body as `body`, its `$ref`s gathered into `$defs` |
| Annotations | From the method: GET is read-only, DELETE destructive, PUT and PATCH idempotent |

Calling a tool makes the request and returns the response's JSON, as
text. Tools give no output schema: MCP wants an object at its root and a
result checked against it, and many answers are arrays. An
error status becomes an error result with the service's own message, so
the agent reads the same reason a script would.

Because the tools come from the running services:

- **A new endpoint is a tool** at the next start, with no change to
  `odezva-mcp`.
- **A changed schema changes the tool**, such as a new field like a port's
  `direction`. The doc comments and `ToSchema` derives that already
  document the API document the tool too.
- **The tools match the services' version**, even when an agent talks to
  an older job service on another machine.

### Choosing what is a tool

The rule is "every operation is a tool", and an operation leaves it only
by saying so on its handler, with a utoipa extension:

```rust
#[utoipa::path(
    get,
    path = "/events",
    extensions(("x-mcp" = json!({ "skip": "a stream; see `jobs_wait`" }))),
    …
)]
```

`x-mcp` also takes `name`, a shorter tool name, and `large: true` for a
response that goes out as a resource link (see below) rather than inline.
Nothing else is configured. A list in `odezva-mcp` would drift from the
handlers; an extension sits on the handler it describes.

### The coverage test

A test in `odezva-mcp` builds both services' API documents in process, as
`--openapi` does, and checks every operation:

- it becomes a tool, or carries `x-mcp.skip` with a reason;
- its tool name is unique and at most 64 characters;
- it has a description;
- its input schema is valid JSON Schema, with every `$ref` resolved.

So a new endpoint that can't be a tool, such as one whose only body is a
byte stream, fails the test until it states what it is.

## The few tools written by hand

Some tasks span services or wait, and no one endpoint covers them. Each
hand-written tool needs a reason in the code, and the rule is to put
logic into a service's API first, where it becomes a generated tool for
free:

- **`run_setup`**: fetches a setup's job spec from the editor and submits
  it to a job service, the least busy one by the same rule as the GUI or
  one the agent names. The editor and the job services stay apart, so
  this belongs in a client.
- **`jobs_wait`**: waits for a job to finish, up to a timeout, and
  returns the job; past the timeout it returns the job as it is, marked
  `timed_out`, and the agent calls again. It asks for the job twice a
  second rather than following the event stream: a running job's state
  carries its progress, and one request at a time is simpler than a
  stream to parse and reconnect. MCP progress notifications carry the
  progress meanwhile, when the call asks for them with a progress token.
- **`jobs_services`**: each job service's name, address and status, or
  why it doesn't answer.

The S-parameters at a few frequencies, a field at a point, or a
Touchstone file are results the GUI wants too. They go into the job
service's API as endpoints or query parameters, not into `odezva-mcp`.

## Large results

A field result can be gigabytes, and an agent's context is small. A
response over 64 KiB is not returned inline. The tool returns a short
text with its size and a resource link to the same request,
`odezva://{service}/{path}` for the API's `/api/{path}` and query, such
as `odezva://alpha/jobs/{job}/results/{output}/{dataset}?start=0`. The
agent reads it as a resource, or more usually calls the same tool again
with the query parameters that cut it down, such as `start` and `count`.
Reading a link repeats the request, so nothing is kept in `odezva-mcp`.
Arrays in NumPy form are never inline.

## Resources

Read-only context, so an agent learns the format without trial and error:

- `odezva://editor/project-schema`: the project file's JSON Schema.
- `odezva://{service}/solvers`: each job service's solvers, with their
  settings and capabilities.
- `odezva://book/{page}`: the book's pages, read from the book's `src`
  folder (`--book`, by default the one `odezva-mcp` was built beside), so
  that they stay current with no copy to keep. A page outside it is
  refused.

## Several job services

`odezva-mcp` takes the editor's address and the job services' addresses,
as `odezva-app` does:

```
odezva-mcp --editor http://127.0.0.1:8081 \
           --runtime http://127.0.0.1:8082 --runtime http://lab:8082
```

The job services share one set of `jobs_` tools, generated from the first
service's document. A service's name is its own, from its status, made
fit for a link (`Alpha` → `alpha`; a second `alpha` becomes `alpha-2`).
With more than one service each `jobs_` tool takes an optional `service`
argument, one of the names, which defaults to the service the job is on
(asked of each the first time, then remembered), to the least busy one
for a new job, and else to the first. `jobs_services` lists them with
their status, versions included; calls to a service of another version
work while its API agrees.

## Transport

- **stdio**, the default: the agent starts `odezva-mcp` and it talks to
  the services over HTTP, local or through SSH forwarding. With Claude
  Code: `claude mcp add odezva -- odezva-mcp --editor … --runtime …`.
- **Streamable HTTP** with `--bind`, for an agent on another machine.

## Open questions

- **The MCP library.** Settled: the official Rust SDK, `rmcp`.
- **How many tools.** Settled by toolsets. The editor and the job
  services have 109 operations together, 106 of them tools, and their
  list takes about 250 KiB, some 64k tokens: each tool carries its own
  copy of the schemas it takes, three quarters of the list, and the
  geometry tools, which carry every shape, take up to 23 KiB each. The
  schemas' descriptions are what tell an agent what a field means, so
  they stay. Clients that load tools on demand handle the list well; for
  others `--toolsets` serves some of them.

## Toolsets

A tool's toolset is its operation's OpenAPI tag, and a service tags each
module's router with the module's name (`odezva_core::api_tags::tag`), so
an endpoint is tagged by the file it is routed from, with nothing to
remember; the tags also make the sections of `/api/docs`. An operation
without one fails the coverage test. The hand-written tools are in
`jobs`. `--toolsets` takes a list of names, and an unknown one is an
error that lists those there are.

## Phases

1. **The bridge.** `x-mcp` on the endpoints it applies to. `odezva-mcp` generates the tools,
   calls them, turns errors into tool errors, and has the coverage test,
   over stdio.
2. **Running.** `run_setup`, `jobs_wait` with progress, resource links
   for large results, the resources, and several job services.
3. **Reach.** Toolsets (done); streamable HTTP when an agent on another
   machine needs it.

## Tests

- The coverage test above.
- The services in process, driven through an in-memory MCP transport:
  `tools/list` matches the operations, less those skipped.
- An agent's session as tool calls: create a 1D project, add a port and
  an output, update the model, run it with `run_setup`, wait, and read
  S11, checked against the solver's own test.
- A 4xx error reaches the agent as an error result with the service's
  message.
- A large array comes back as a resource link, and its resource reads.
