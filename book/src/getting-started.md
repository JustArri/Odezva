# Getting started

## What you need

- **Rust** 1.85 or newer (the workspace is edition 2024), from
  [rustup](https://rustup.rs).
- **Bun**, to build and serve the GUI. Run `bun install` once in
  `odezva-app/frontend`.
- A GPU is **optional**: the CPU solvers run anywhere. The GPU solvers
  step on any GPU that wgpu reaches through Vulkan, Metal or Direct3D 12,
  and refuse CPU renderers ([Choosing a GPU](services.md#choosing-a-gpu)).

## The programs

Odezva is several programs (see [Services and ports](services.md)):

| Program | Crate | Role |
|---|---|---|
| `odezva-editor` | `odezva-editor` | the project editor, port 8081 |
| `odezva-runtime` | `odezva-runtime` | the job service, port 8082 |
| `odezva-fdtd-1d`, `odezva-fdfd-1d` | `odezva-solvers-1d` | the 1D solvers |
| `odezva-fdtd-2d`, `odezva-fdtd-2d-gpu` | `odezva-solvers-2d` | the 2D solvers |
| `odezva-fdtd-3d`, `odezva-fdtd-3d-gpu` | `odezva-solvers-3d` | the 3D solvers |
| `odezva-app` | `odezva-app` | the GUI, port 8080 |
| `odezva-mcp` | `odezva-mcp` | the [MCP server](mcp.md), for agents |

The job service runs each job in a process of a
[solver program](services.md#solver-programs), which it looks for in its
own directory. Build them together, so they land side by side.

## Running for development

One script builds the services and the solver programs, generates the
GUI's API clients from them, and starts everything:

```bash
scripts/dev.sh
```

It runs the editor on port 8081 and two job services on ports 8082 and
8083, and starts the GUI's development server on port 5173. Open
<http://localhost:5173>. Ctrl+C stops them all.
`scripts/dev.sh --release` builds everything optimized: slower to build,
much faster to run. Environment variables change the rest:

| Variable | Default | |
|---|---|---|
| `RUNTIMES` | 2 | how many job services run, on ports counting up from the first's |
| `GPUS` | none | `--gpus` for every job service, such as `0,1` or `3090,3050`: one worker per GPU |
| `WORKERS` | 1, or one per GPU | workers per job service |
| `EDITOR_BIND`, `RUNTIME_BIND` | `0.0.0.0:8081`, `0.0.0.0:8082` | the addresses the editor and the first job service listen on |
| `GUI_PORT` | 5173 | the development server's port |

`scripts/dev.sh --help` sums them up.

## Building a release

1. **The services and solvers**, optimized, from the workspace's root:

   ```bash
   cargo build --release --workspace
   ```

   The programs are in `target/release`. Set `ODEZVA_COMMIT` to stamp the
   commit into them ([License](license.md)).

2. **The GUI**, in `odezva-app/frontend`:

   ```bash
   bun run build
   ```

   It builds the editor and the job service first, to generate its API
   clients from them, then writes the front end to `build/`.

3. **The GUI's server**, which embeds that front end in a release build,
   so build it after step 2:

   ```bash
   cargo build --release -p odezva-app
   ```

   A debug build reads `build/` from disk instead.

Then start each program:

```bash
target/release/odezva-editor
target/release/odezva-runtime
target/release/odezva-app
```

and open <http://localhost:8080>.

## Configuring

Each program takes its options on the command line; `--help` lists them,
and [Services and ports](services.md#options) explains them:

- **Addresses**: `--bind` for each program; `odezva-app --editor <url>`
  and `--runtime <url>` tell the GUI where the services are, when they
  are not on its own host's default ports.
- **Several job services**, on one machine or several: one `--runtime`
  per service ([Several job services](services.md#several-job-services)).
- **GPUs and workers**: `odezva-runtime --gpus` and `--workers`
  ([Choosing a GPU](services.md#choosing-a-gpu)).
- **Solvers elsewhere**: `--solver` and `--remote` host a solver program
  from another place, or over SSH on another machine
  ([Solver programs](services.md#solver-programs)).
- **Agents**: `odezva-mcp --editor <url> --runtime <url>`
  ([Agents over MCP](mcp.md)).
- **Data**: projects are saved in `~/.local/share/odezva/projects`, jobs
  and results in `~/.local/share/odezva/jobs`
  ([Data on disk](services.md#data-on-disk)).

## A first project

A dielectric slab between two ports, the classic test of any field solver:

1. **Create a project** on the start page: a name, the dimension (1D),
   the length and frequency units, and the frequencies of interest, say 1
   to 10 GHz.
2. **Parameters:** add `d = 10` (the slab's thickness) and `eps = 4`.
3. **Materials:** add a material "glass" with ε_r = `eps`.
4. **Geometry:** add three objects: air from 0 to 30, the slab from 30 to
   `30 + d` made of glass, and air again from `30 + d` to 70.
5. **Ports:** with the buttons beside the geometry tree's filters, add a
   waveguide port on z-min and one on z-max.
6. **Outputs:** the same way, add S-parameters, and a field probe at
   z = 20.
7. **Setups:** add a setup; it runs with the 1D FDTD solver. Its defaults
   work: 20 cells per wavelength, stopping when the energy has decayed by
   40 dB.
8. **Check project** and look at the Issues panel: it lists anything that would
   stop a run.
9. **Run.** The job appears in the Jobs panel with its progress; when it
   finishes, the Results section plots the S-parameters and the probe's
   signal and spectrum.

Change `d` or `eps` and run again: the old job is marked *outdated*, and both
stay available for comparison.
