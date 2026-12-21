# Solver programs

The job service links no solver. Each solver is a program of its own, and
every job runs in a fresh process of it, so that solvers are separate
programs that report their own capabilities, as the project format and the
Solvers page already assume.

## Crates

| Crate | What it holds |
|---|---|
| `odezva-core` | Project, model, job types, results, `.npy` |
| `odezva-solver` | The `Solver` and `Mesher` traits, recording outputs from fields, combining finished runs, the process protocol on both sides, and `serve::main`; a test solver for tests only, behind its `testing` feature |
| `odezva-solvers-1d` | The 1D FDTD and FDFD, sharing grid, mesher and sampling; the programs `odezva-fdtd-1d` and `odezva-fdfd-1d` |
| `odezva-runtime` | Queue, store, HTTP API and events; hosts solver programs |

A solver program's `main` is one line:

```rust
fn main() -> ExitCode {
    odezva_solver::serve::main("odezva-fdfd-1d", vec![Arc::new(Fdfd1d)])
}
```

`serve::main_with` takes options of the program's own besides the
protocol's. The FDTD and FDFD share one crate,
since the FDFD reuses the FDTD's problem setup, grid and sampling, but
build to two programs, so each can be replaced, versioned or run elsewhere
on its own.

## The protocol

Unchanged from [workers](workers.md), plus where arrays go: `solvers` and
`meshers` describe, `mesh` meshes, and `run` reads a job spec line and
writes JSON-line events until `finished`, `failed` or `cancelled`.

`serve` runs job after job in one process: each job is a line
`{"spec": <job spec>, "data": <dir or null>}`, answered as `run` answers
it, and a `cancel` line cancels the job before it. It ends at the end of
its input, or when no job has come for `--idle` seconds (30 by default,
given before the subcommand: `<program> --idle 5 serve`). What a solver
opens once stays open for the next job: the 3D GPU solver keeps its GPU.

`run --data <dir>` writes the arrays as `.npy` files under `dir`, laid out
as the job store keeps them (`<output id>/<dataset>.npy`,
`diagnostics/<id>/<dataset>.npy`), and ends with `stored`, carrying only
the index. The job service passes the job's own data directory, so a long
field series goes from the solver to the store once, as binary, and the
store only writes `results.json`. Without `--data`, results come inline,
as before.

The `Solver` trait has `run_into(input, context, dir)` for this. Its
default runs `run` and writes the arrays itself, so in-process solvers, as
in tests, store the same files; a process solver passes `--data` instead.
The pool runs every job through it; combinations of finished runs, which
the job service computes itself, still save their results as before.

## Hosting

At start the job service hosts, in order, with later ids replacing
earlier ones:

1. `odezva-fdtd-1d` and `odezva-fdfd-1d` from its own directory, unless
   `--no-default-solvers`; a missing one is a warning, not an error, so a
   job service can run with just some solvers;
2. each `--solver <command>`, its arrays as files;
3. each `--remote <command>`, its arrays inline.

Programs are found beside the job service rather than on `PATH`, so that a
build or an install of the whole workspace is consistent: a runtime never
picks up another version's solver by accident. `--solver` names any other.

## Choices

- **Processes over stdio**, chosen over an HTTP server per solver and over
  dynamic libraries. A crashing or leaking solver takes only its job; a
  cancel is a line, a closed pipe or a kill; the same program is the
  remote worker; and a solver can be written in any language. Dynamic
  libraries would share the job service's address space and need a stable
  ABI; servers would need ports, discovery and authentication.
- **Processes that serve job after job**, rather than one per job.
  Starting a process costs a few milliseconds, but opening a GPU on WSL
  takes over a second, which an 18-point study of a small RFID tag paid
  per point: serving them all from one process took the study from 142
  to 129 s. The process itself ends when no job comes for a while, so the
  job service keeps no timer: it keeps the processes that finished a job,
  per GPU, and gives the next job to one still running, else starts one.
  A process that ends just as a job comes, without a word, passes the job
  to a new one. A process whose job failed or was cancelled is ended,
  since its state, such as its GPU, may be the cause.
- **Arrays as `.npy` files** where the store reads them, because JSON
  costs about 20 bytes and a parse per number. Over SSH the directory is
  not shared, so `--remote` keeps them inline.
- **Found beside the job service**, see above.

## Elsewhere

- **CST** runs its solvers as processes of its own frontend, and
  distributes them through DC Solver Servers registered with a DC Main
  Controller, services installed on every node.
- **openEMS** is an engine program reading an XML description and
  writing HDF5 files, driven by Octave or Python scripts: the same split
  of a description in and files out.
- **Elmer** runs `ElmerSolver` on a solver input file, with results as
  files.
- The **Language Server Protocol** is the precedent for JSON over stdio
  between a host and tools in any language.

## Tests

- `odezva-fdtd-1d` and `odezva-fdfd-1d` describe their solvers and mesher
  exactly as in process, each one solver; their results and final progress
  are identical to in-process runs.
- The FDFD program's arrays, written with `--data`, are the same files byte
  for byte as an in-process run's.
- Cancelling a millisecond-long FDTD job through its program ends it as
  cancelled within two seconds; a spec naming a solver the program lacks
  fails, naming it.
- These first ran on an `odezva-test-solver` program, removed once the
  real programs covered them.
- In the GUI, through a job service with no solver code of its own, FDTD
  and FDFD jobs of the "Claude sparse transforms" project give results
  identical to the in-process runs before.
