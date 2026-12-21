# Workers

Since [solver programs](solver-binaries.md), `odezva-worker` is gone: every
solver is a program speaking this protocol, `--remote` hosts one on another
machine, and `--solver` one on this machine. The rest of this page is the
design as it was made.

A job service runs jobs on worker threads of its own process. Remote
workers let it run them elsewhere: on a bigger machine, a cluster node, or
simply in another process, so that a solver that crashes or leaks takes
only its job with it.

## The worker program

`odezva-worker` links the same solvers as the job service and runs one job
per process:

- `solvers` and `meshers` print their descriptions, the same JSON as the
  job service's `GET /api/solvers` and `GET /api/meshers`.
- `run` reads a job spec on its first input line and writes events, one
  JSON object per line: `progress` while it runs, then exactly one of
  `finished` with the results, `failed` with the error, or `cancelled`. A
  later `cancel` line cancels the job; so does the end of its input.
- `mesh` reads a job spec and writes the mesh, or why it failed.

The worker checks the spec itself, as a job service does before it queues
one and again before it runs: it trusts no caller.

## Hosting a worker's solvers

`odezva-runtime --remote <command>` runs `<command> solvers` and `<command>
meshers` at start, and hosts each solver it lists as a `ProcessSolver`: an
implementation of the same `Solver` trait whose `run` sends the spec to a
`<command> serve` process (one that waits from an earlier job, or a new
one), forwards progress to the job's context, writes `cancel` when the
job is cancelled, and returns the results or the error
([solver programs](solver-binaries.md#the-protocol)).
Everything around it stays: the queue, the store, events, checks, results
endpoints and the GUI. A worker solver replaces a built-in one with the
same id.

The command runs through `sh -c`, so it can be any command line:
`odezva-worker` for a local process, `ssh node odezva-worker` for another
machine, or a container runner. No new network service, port or
authentication is involved: whatever starts the command carries the job.

## Choices

- **A process per job**, not a long-lived worker that pulls jobs. It needs
  no registration, heartbeat or reconnection protocol; cancellation is a
  line, or closing a pipe, or at worst killing the process; and a worker
  cannot hold stale state between jobs. Starting a process costs
  milliseconds against runs of seconds or more.
- **The job service starts workers**, rather than workers polling a queue
  over HTTP. A polling design would need workers to authenticate to the job
  service and the job service to be reachable from them; pushing a command
  over SSH reuses access that already exists. A pull-based worker pool can
  still be added later on top of the same `run` protocol.
- **JSON lines** with results inline. Serde's exact float parsing
  (`float_roundtrip`) makes results cross bit for bit: a job run through a
  worker equals one run in process. Large field series make this slow, so
  a program on the job service's machine now writes its arrays as files in
  the job directory instead ([solver programs](solver-binaries.md)).
- **End of input cancels.** If the job service stops or an SSH connection
  drops, the worker sees its input close and cancels, so no orphaned run
  keeps a remote machine busy.

## Elsewhere

- **CST** distributes jobs through its DC Main Controller and Solver
  Servers, services that must be installed and reachable on every node; a
  frontend submits to the controller.
- **openEMS** and **Meep** run as scripts; distribution is left to MPI and
  batch systems (Slurm and the like), which start processes much as
  `--remote` does.
- **COMSOL** runs cluster jobs by starting batch processes on nodes over
  SSH or a scheduler, from its desktop or server.

The `--remote` command line is the smallest version of the batch-system
approach and fits a scheduler too: a command that submits to Slurm and
streams its output back is also a worker command.

## Tests

- A worker describes its solvers and meshers exactly as the runtime does.
- A test-solver job through the worker gives results equal to one run in
  process, with the same final progress.
- The worker's mesh of a 1D FDTD setup equals the in-process mesher's.
- Cancelling a slowed-down job ends it as cancelled within two seconds.
- A spec naming a solver the worker lacks fails the job, naming it.
- In the GUI, a 1D FDTD job of the "Claude sparse transforms" project run
  through `--remote target/release/odezva-worker` gives S-parameters and a
  field monitor identical to the earlier in-process run.
