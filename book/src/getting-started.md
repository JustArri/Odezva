# Getting started

## Running Odezva

Odezva is three programs: the project editor, the job service and the GUI
(see [Services and ports](services.md)). For development, one script starts
all of them:

```bash
scripts/dev.sh
```

It builds and runs the editor on port 8081 and two job services on ports
8082 and 8083, and starts the GUI's development server on port 5173. Open
<http://localhost:5173>. Ctrl+C stops them all.

The script builds the solver programs too, and the job services host
them from beside themselves (see [solver programs](services.md#solver-programs)).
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

Without the script, run each yourself:

```bash
cargo run -p odezva-editor
cargo run -p odezva-runtime
cd odezva-app/frontend && bun run dev
```

Or build the GUI once (`bun run build` in `odezva-app/frontend`) and serve it
with `cargo run -p odezva-app` on port 8080.

## A first project

A dielectric slab between two ports, the classic test of any field solver:

1. **Create a project** on the start page: a name, the length and frequency
   units, and the frequencies of interest, say 1 to 10 GHz.
2. **Parameters:** add `d = 10` (the slab's thickness) and `eps = 4`.
3. **Materials:** add a material "glass" with ε_r = `eps`.
4. **Geometry:** add three objects: air from 0 to 30, the slab from 30 to
   `30 + d` made of glass, and air again from `30 + d` to 70.
5. **Excitations:** add a waveguide port on z-min and one on z-max.
6. **Outputs:** add S-parameters, and a field probe at z = 20.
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
