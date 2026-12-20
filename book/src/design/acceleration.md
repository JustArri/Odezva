# Acceleration

Status: proposed on 2026-12-16; the 2D GPU solver built on 2026-12-17
([design](fdtd-2d-gpu.md)), and the 3D GPU solver since
([solver](../solvers/fdtd-3d-gpu.md)), the 3D one taking everything the
3D FDTD does; the rest not built; open questions at the end.

The user asked for acceleration methods, possibly as different solvers
for different kinds of acceleration, with an RTX 3050 (4 GB, laptop) to
use. The roadmap had GPU acceleration as a setting inside each 3D solver.
This proposes instead **one solver program per kind of acceleration**,
beside the plain one, because the kinds differ in what they can take, and
a solver's [capabilities](../solvers/capabilities.md) already say that per
solver:

- a GPU solver starts with fewer features (no general update, no
  elements) and says so in its capabilities, so the editor's checks tell
  a user before a run, not during one;
- its own settings (device, precision) belong to it, not to the plain
  solver;
- the plain solver stays the reference that the accelerated ones are
  tested against, run for run, on the same project.

The project, job specs, results and the solver protocol stay as they are.
An accelerated solver is one more program the job service starts per job
([solver processes](solver-binaries.md)).

## Kinds

| Solver | Accelerates by | For | When |
|---|---|---|---|
| `fdtd_3d` | threads over flat arrays | everything, the reference | with 3D |
| `fdtd_3d_gpu` | the GPU, Vulkan compute through wgpu | large 3D runs of constant materials, PEC, PML, plane waves, ports, probes and monitors | phase 1 done ([measurements](../solvers/fdtd-3d-gpu.md#speed)) |
| `fdtd_3d_subgrid` | finer cells only where needed, stepped more often (subgridding with local time steps) | small features in large domains | after the GPU solver |
| `fdtd_2d` | threads, as now | 2D | done |
| `fdtd_2d_gpu` | the GPU, as `fdtd_3d_gpu` would | large 2D runs of constant materials, PEC, PML, plane waves, ports, probes and monitors | done |

1D stays on the CPU. 2D was meant to as well, a GPU spending small runs
on transfers and launches; built anyway as the first step towards
`fdtd_3d_gpu`, it steps runs of 10⁵ points and more 4–6 times faster
than 12 threads ([measurements](fdtd-2d-gpu.md#speed)).

## The GPU solver

**Why Vulkan through wgpu.** The machine's NVIDIA driver serves Vulkan
1.4, and CUDA's driver API without a compiler (no nvcc, no NVRTC). wgpu
compiles WGSL at run time on Vulkan, and on Metal and DirectX 12 for
other users, and needs no toolkit installed. CUDA would need PTX built
elsewhere and runs on NVIDIA only.

**Precision.** The GPU steps in f32: consumer GPUs run f64 at 1/32 to
1/64 of f32, and FDTD is limited by memory bandwidth, which f32 halves.
f32 holds a field to about 10⁻⁷ of its peak, which sets the floor of
what can be resolved: a PML reflecting below 10⁻⁶ cannot be checked at
that level, and an energy decay to −60 dB is about the limit for a
stop. Sums over time (spectra, energies, the energy balance) stay in f64
on the CPU from values the GPU gathers each sampling step.

**Memory.** Six field components, two coefficients each, and ψ only in
the PML: some 70 bytes per cell in f32, so about 55 million cells on
4 GB, a 380³ grid.

**Layout.** As the 3D FDTD will have it: one flat array per component,
the update as loops over index ranges with no per-cell dispatch. Each
loop becomes a compute kernel; the PML's correction is a kernel over its
own index list; the incident field's 1D grids stay on the CPU, and their
few values per step are uploaded with each step's sources.

**Recording.** The [recording](recording.md) plans taps as index lists.
The GPU gathers every tap's values into one buffer per sampling step, one
kernel, and copies only those back; the CPU's recording takes them as it
takes the CPU solver's.

**What it refuses at first.** Materials that vary in time or are
dispersive or nonlinear (the general update), lumped elements, Bloch
runs and conformal walls: its capabilities say so, and a project that
needs them runs on `fdtd_3d`. Each can follow as a kernel of its own.

**Tests.** Every test of `fdtd_3d` that the GPU solver supports runs on
both, and the two agree within f32's precision. Tests need a GPU, so
they are skipped where none is found.

## Around the solvers

- The job service treats a GPU as a resource: a job for a GPU solver
  waits for a free one as jobs wait for a worker.
- `/api/status` reports each machine's GPUs and their memory, and the
  automatic pick of a job service prefers one with a free GPU for a GPU
  solver's job.
- A setup names its solver, so choosing acceleration is choosing the
  solver; the GUI's setup form shows each solver's capabilities
  ([one solver at a time](../solvers/capabilities.md)).

## Elsewhere

- **CST** accelerates its time-domain solver by GPU (CUDA, NVIDIA only)
  and by MPI across machines, as options of one solver; not every
  feature runs on the GPU.
- **Meep** has no GPU support; it splits the grid over MPI processes.
- **Tidy3D** runs on GPUs in the cloud only.
- **Lumerical** has a GPU option for its FDTD, with a reduced feature
  set that its documentation lists.
- **openEMS** has SIMD (SSE) engines and multithreading as engine
  choices, the closest to the separate solvers proposed here.

## Open questions

1. **Separate solvers or one solver with a device setting?** This
   proposes separate solvers, which changes the roadmap's earlier entry.
2. **wgpu as a dependency** of the GPU solver only. It is large (naga,
   wgpu-hal), but it stays out of every other program.
3. **f32 on the GPU**, with the precision floor above, or f64 at a
   fraction of the speed?
4. **When**: the GPU solver needs `fdtd_3d` first, which the roadmap has
   after the 2D FDTD.
