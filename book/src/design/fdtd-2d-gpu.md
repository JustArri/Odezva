# 2D FDTD on a GPU

Status: built on 2026-12-17 (designed and built autonomously, at the
user's request). It follows the [acceleration](acceleration.md) proposal:
one solver program per kind of acceleration, beside the plain one.

`fdtd_2d_gpu` is the [2D FDTD](fdtd-2d.md) with its fields stepped on a
GPU. Everything else is the 2D FDTD's own code: the mesh, the averaged
materials, conformal walls, the CPML, plane waves, waveguide ports and
their mode solver, and the whole recording. Only the step of the fields
moves, so the two solvers stay one implementation tested against itself.

## How others do it

FDTD is bound by memory bandwidth: each point and step reads a few
values and does a few multiplications. GPUs win by bandwidth, an RTX 3050
laptop's 190 GB/s against some 50 GB/s of a laptop's memory. What the
literature adds on top:

- **Single precision.** gprMax, Tidy3D and Lumerical step in f32 on
  GPUs; consumer GPUs run f64 at 1/32 to 1/64 of the speed, and f32
  halves the bytes.
- **Temporal blocking** (diamond or wavefront tiling) keeps a tile in
  shared memory over several steps. It pays most in 3D and on CPUs
  with small caches; on a GPU it needs halos that grow with the steps
  blocked. Left as an experiment for 3D.
- **Systolic updates** (2025) split the domain into subdomains stepped
  out of sync to relax bandwidth: for H100-class GPUs and 3D.
- **Few transfers.** Fields stay on the GPU; only what is recorded
  comes back.

Sources: gprMax on GPUs ([Warren et al.](https://repository.uwl.ac.uk/id/eprint/5755)),
Tidy3D's [benchmark against Meep](https://docs.flexcompute.com/projects/tidy3d/en/latest/notebooks/MMIMeepBenchmark.html),
Meep's parallelism ([arXiv 2510.04262](https://arxiv.org/abs/2510.04262)),
temporal blocking ([arXiv 2306.03336](https://arxiv.org/abs/2306.03336),
[arXiv 1510.05218](https://arxiv.org/abs/1510.05218),
[arXiv 1410.3060](https://arxiv.org/abs/1410.3060)), systolic updates
([arXiv 2502.20610](https://arxiv.org/abs/2502.20610)), and kernels split
per field component ([ICCS 2024](https://www.iccs-meeting.org/archive/iccs2024/papers/148330341.pdf)).

## The engine

- **Layout.** One f32 buffer holds all six components at `c · size + i`,
  with `i = p + sx · q` as the CPU's arrays. ψ (8 arrays, used only in
  the PML), the axes' inverse lengths and PML coefficients per p and per
  q, and the energy weights each have one buffer. The update's a and b
  take few distinct values (one per material and per averaged mix), so
  they sit in a table of distinct pairs and each point holds its pair's
  place: 4 bytes per component and point instead of 8. The shader is
  compiled per run with the grid's sizes as constants.
- **Kernels.** One for H and one for E over the grid, each with the CPML
  fused in: a point inside the PML updates its ψ and adds it right after
  its own update, in the order the CPU applies it. Conformal walls are a
  sparse kernel (each cut H adds its terms of E); periodic axes copy
  ghost cells; plane waves' and ports' corrections add values per target.
- **Batches.** Up to 64 steps go to the GPU in one submission. Before a
  batch, copies of the plane waves' and ports' 1D grids step through it
  on the CPU and record what each correction adds per step; the GPU takes
  them as one upload. The recording keeps its own copies of the 1D
  grids, stepped with it, for the incident field it adds to samples.
- **Pipelining.** Each batch has two sets of buffers. As soon as a batch
  comes back, the next one is led and submitted, and the GPU steps it
  while the CPU records the one that came back. A batch is not submitted
  past an extrapolation's check, which may stop the run.
- **Gathering.** After each step a kernel copies the values the
  recording will read into a buffer; after the batch they come back in
  one transfer and go into a CPU copy of the fields at their own indices,
  so the recording reads them unchanged, in f64. What a step reads is
  known ahead: every step's ports, flux lines and lossy points, and each
  tap whose output takes a sample then. The recording answers that
  without its state ([`TimeRun::reads`](../../../odezva-solver/src/recording/mod.rs)),
  so a time monitor costs transfers only on its snapshot steps, and only
  for E, H or both as its field needs.
- **Energy.** A reduction kernel sums weight · value² per workgroup,
  every 16 steps and at the end of each batch, and the CPU adds the
  partial sums in f64. A batch ends where the extrapolation checks, so a
  run that stops there has its fields and energy at that step.

## What it takes

Constant materials (averaged at interfaces), perfect conductors with
conformal walls, every boundary, plane waves and waveguide ports, probes,
monitors, S-parameters, port signals and the energy balance. It refuses
materials that vary or are dispersive or nonlinear, lossy metal, lumped
elements, discrete ports and sources, and Bloch-periodic runs: its
capabilities say so, and a run that needs them says to use `fdtd_2d`.

## Precision

f32 holds about 7 digits. Against the CPU solver run for run, probes,
monitors, S-parameters and the energy balance agree to about 10⁻⁶ of
their largest values; the tests require 10⁻⁴. A difference near 0 (a
balance's residual, the energy left at the end) is compared with what
came in instead.

## Speed

Measured on a laptop's RTX 3050 (4 GB) against `fdtd_2d` on its 12
threads: a 300 mm open square with a dielectric rod, a plane wave, 2 ns
stepped (the ignored test `benchmark`, `CELLS=40,80,160`):

| Points | CPU | GPU | Faster |
|---|---|---|---|
| 286 000 | 2.53 s | 0.57 s | 4.5× |
| 286 000, E monitor | 3.10 s | 0.86 s | 3.6× |
| 1 082 000 | 26.5 s | 4.19 s | 6.3× |
| 1 082 000, E monitor | 25.7 s | 5.31 s | 4.8× |
| 4 223 000 | 168 s | 27.8 s | 6.0× |

The example projects (iris filter, ring resonator, photonic crystal
bend, horn, reflector, double slit, lens; 10⁴ to 10⁵ points) take
1.6–3.5 s on either but the largest, the photonic crystal bend: 36.5 s
on the CPU, 13.8 s on the GPU. Small runs are spent in meshing, port
modes and recording, which stay on the CPU.

What each step changed, at 1 082 000 points with an E monitor (CPU
28–34 s):

| Change | GPU |
|---|---|
| first working version | 13.6 s |
| the recording samples only what a monitor needs (E, H or both), on all threads; `fdtd_2d` gains alike | 7.3 s |
| pipelining: the GPU steps a batch while the last is recorded | 4.8 s |
| a table of distinct coefficients for a and b | 4.2 s, without the monitor |

And what did not:

- **Workgroup shapes** 16×16, 32×8, 64×4, 128×2, 32×4: all within 1 %.
- **Leaving out bounds checks** in the shaders: no change.
- **16-bit places** in the coefficient table, two per word: 1.5 %, not
  worth a second code path.
- Without the update kernels a batch takes an eighth of its time: the
  updates are the cost, and the energy sums, walls and corrections are
  not.

A plain copy reaches 81 GB/s through wgpu on this GPU (the ignored test
`copy_bandwidth`), well below the 190 GB/s on paper. The update moves
about 12 bytes per component and point (the field, its two neighbors'
share, the coefficients' place and the axes'), so the 2D update is near
what the memory gives; temporal blocking, which reuses values across
steps in on-chip memory, is the step left, and pays more in 3D.
