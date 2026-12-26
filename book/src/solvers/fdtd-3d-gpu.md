# 3D FDTD on a GPU

`fdtd_3d_gpu`, the [3D FDTD](fdtd-3d.md) with its fields stepped on a
GPU through Vulkan compute (wgpu). It is a program of its own,
`odezva-fdtd-3d-gpu`, that the job service starts per job. Everything
but the step is the 3D FDTD's own code, so its settings, mesh, materials,
recording and results are the same; only the fields are held in f32 on
the GPU, spectra and energies are summed in f64 on the CPU. Its results
agree with the 3D FDTD's to between 10⁻⁷ and 10⁻⁵ of their largest
values ([design](../design/fdtd-3d.md#on-a-gpu)).

It takes all that the 3D FDTD takes: materials averaged
where they meet, that may vary in space and time, be dispersive or
nonlinear; perfect conductors with conformal walls and lossy metals,
every boundary with
a convolutional PML on open faces, plane waves at any angle, Bloch-periodic
cells for plane waves across periodic faces among them, waveguide
ports with port signals, discrete ports, voltage and current sources,
lumped elements whose values may vary in time, diodes, circuits,
Touchstone blocks of up to 15 poles, probes, field monitors at frequencies and at
times, extrapolated stops, and the energy balance, but for what
dispersive materials absorb,
whose polarizations stay on the GPU. It needs
a GPU with Vulkan, Metal or DirectX 12; a run on a machine without one,
or whose grid needs a buffer larger than the GPU binds, fails and says
to run the setup with `fdtd_3d`. It reads wgpu's `WGPU_*` environment variables: on WSL, whose
Vulkan driver (Mesa's Dozen) is not conformant and is hidden by default,
`WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` lets it use the GPU.

## Settings

The [3D FDTD's](fdtd-3d.md#settings), all but `precision`: the fields
are always single precision. `threads` sets the CPU threads that sample
monitors.

## On the GPU

The solver steps on the GPU wgpu prefers, a discrete one first, or the one
its job service's worker was given: see
[Choosing a GPU](../services.md#choosing-a-gpu).

The fields, ψ of the PML and the plane waves' and launched port modes'
1D grids all stay on the GPU, so a step sends only each source's value
and reads back only what the recording samples. Steps run in batches of
64: the GPU steps a batch, gathering after each step the values the
probes and monitors read, the ports' measuring planes, whose
overlaps the CPU takes in f64, and the energy balance's flux surfaces
and lossy points, and summing the energy where the stop checks it, while
the CPU records the batch before; the next batch is queued before the
CPU waits for one, so the GPU never waits for the CPU. Each component's update is written out for its axes
when the run starts, with its PML terms only where its axes have PML.
Each dispatch costs a step some 7 µs on an RTX 3090 under WSL whatever it
does, so work that touches nothing in common shares one: the plane
waves' and ports' 1D grids step in workgroups of the field update past
the grid's, the energy and the gathered values are taken in one, and the
general points' fields are kept for E and H at once.

Straight thin wires step on the GPU as on the CPU: each segment's
current before E's update, from E along its taps and its nodes' charges;
after it, before the walls read E, the currents given to the E edges and
the charges stepped. Segments share edges, and a GPU adds no floats at
once, so each edge gathers the segments that give to it, one thread per
edge. A lossy wire's impedance steps with its current, and the balance
gathers its loss each step. Their energy joins the grid's in the
balance. In a subgrid they lie in the fine box, which steps them.

Elements, discrete ports and sources step on the GPU too, after E's
update, each as the linear map the elements' engine plans for its step:
the CPU plans a batch's steps while the GPU steps the one before, and
sends each sheet's drive per step, and its whole map where its values
vary in time. The GPU gathers each sheet's E as the update left it, and
the engine replays the step from it on the CPU, in double precision, so
the elements' books, the ports' waves and the energy balance are the
3D FDTD's own. Diodes and circuits solve each step by Newton's method,
and multiport blocks by a solve across their ports, which stays on the
CPU: with one in the setup the GPU takes one step at
a time, the CPU solves them from the E the step left, and their E goes
back before the next step, which the CPU encodes while the GPU takes the
one before. Submitting it and reading it back still cost some 0.5 ms a
step on an RTX 3090 under WSL, so a run with a diode pays on a large
grid: a diode beside the sphere below took 2.5 s against the 3D FDTD's
3.5 s at 20 cells per wavelength, and 4.9 s against 35 s at 40 (607
steps a second, against 875 without the diode). A lossy
metal's walls add their surface impedance's memory in the walls' kernel,
and a kernel after H's corrections steps the impedance's currents and
keeps what the energy balance reads.

A Bloch-periodic run's two field sets, the complex field's real and
imaginary parts, each take their own range of the buffers that hold
state, and step in turn; after each half step a kernel turns the far
side's values into the periodic faces' ghosts and last nodes, reading
and writing both sets. The plane wave's 1D grid along the normal steps
on the CPU a batch ahead, and each step sends the few values of it the
corrections read. A 20 mm square cell with a dielectric disc and a wave
at 30°, 2 ns, took 3.1 s against the 3D FDTD's 43 s at 60 cells per
wavelength, and 2.2 s against 9.5 s at 40; at 20 the GPU's opening
outweighs the steps, 2.0 s against 1.5 s (`speed_bloch`, as below).

Points in materials that vary in time, are dispersive or are nonlinear
step on the GPU too, after the fixed update, as on the CPU. Their values
that change in time are evaluated on the CPU for a whole batch while the
GPU steps the one before, and sent with the sources' values. The energy
the stop checks counts such a point at its permittivity before the run,
and leaves out nonlinear energy, so a run stopping on energy decay may
end a check later or sooner than on the CPU.

## Subgridding

With `subgrid` `auto` or `on` the GPU steps the fine box and the coarse
grid as the [CPU does](fdtd-3d.md#subgridding), refusing the same, and
a dispersive background too. The coarse grid is a second set of the
solver's buffers and kernels, stepped in the fine box's batches: after
the fine box's H its H and then a kernel that holds the H the box
covers and keeps the surface's E; after the fine box's E its E, then
three kernels: the fine faces' sums around each fine edge of the
surface, the coarse surface's E from them, and the fine surface's E
interpolated. Where the box's sides cross a PML (a box that reaches a
waveguide port's face) the sums and the surface's E stretch their
differences there, with their ψ in a buffer of their own. The coarse
grid's energy is summed where the stop checks it. Its results agree
with the CPU's to 10⁻⁶ in S₁₁ (a subgridded dipole), and in S of a
microstrip ported through the PML.

The gain is smaller than on the CPU, since each dispatch has a cost of
its own whatever it does. On the slow point of the RFID tag at ratio 4,
the step's GPU time is 88 µs against the full mesh's 113: the fine
box's H update takes 6 µs against 44, but the coarse grid and the
coupling add six dispatches and 50 µs. The run takes 5.6 s against
6.1 s, with S₁₁ within 0.001 of the full mesh's. Stepping the coarse
grid less often than the fine box, as local time steps would, is what
would take that share down.

## Speed

A dielectric sphere in an open box, 2 ns, on an RTX 3090 against 32
threads of a Ryzen 9 7950X3D, each run alone (`cargo test --release -p odezva-solvers-3d
speed -- --ignored --nocapture`, `CELLS` setting the cells per
wavelength, `LOAD=diode` or `LOAD=resistor` putting one beside the
sphere):

| Cells per wavelength | Steps | `fdtd_3d` | `fdtd_3d_gpu` | Faster |
|---|---|---|---|---|
| 20 (0.53 M points) | 1477 | 3.1 s | 1.7 s | 1.8× |
| 30 | 2242 | 11.9 s | 2.2 s | 5.4× |
| 40 (2.5 M points) | 2953 | 33.9 s | 3.3 s | 10.3× |

The GPU opens on a thread of its own while the grid is built, which
hides the second WSL takes to find it, and a solve's runs share it, as
do the later jobs of the same solver process
([solver programs](../design/solver-binaries.md#the-protocol)). Of
the 40-cell run, the GPU steps for about 1.8 s, some 4 billion points a
second. The update moves some 85 bytes a point and step: each point's
place in the table of coefficients takes 16 bits where the table has
no more than 65 536 entries, 32 otherwise. The shape of its workgroups
changes it by less than 5 %; on small grids the step's many small
dispatches cost more than its points.

A run logs where its stepping went with its `stepped` line
(`ODEZVA_LOG=info`): its updates a second, and the time spent preparing
batches on the CPU, waiting for the GPU and on the CPU's own steps. With
`ODEZVA_GPU_PROFILE` set, it times every kernel of one batch in 50 with
GPU timestamps (where the GPU has them inside passes) and logs each
kernel's time per step.

The kernels are compiled without wgpu's checks of every index into a
buffer, which it otherwise adds where the driver does not check them
itself: every index the kernels form is in range by construction. On a small RFID tag (465 k cells) that took the
GPU's step from 177 to 141 µs, with the same results to the bit, and an
18-point study of it from 170 to 142 s. With `ODEZVA_GPU_CHECKED` set, a
run keeps the checks, to rule out an index out of range.

The absorbing layers' state ψ along y is laid out along x within each
layer, as the threads run, so that neighboring threads read neighboring
values. On that tag, whose 24 layers a side hold 7.4 MB of ψ, the step
went from 141 to 134 µs. Each update then moves some 27 MB in 53 µs,
about 510 GB/s, against some 620 GB/s that a plain copy reaches on the
RTX 3090 through WSL: the updates are near the memory's limit. The
conductors' walls, lossy surfaces, sheets and the recording take 5 to
9 µs each, mostly what any dispatch costs there.

A flexible-PCB RFID tag (661 k cells, 127 745 steps, a 0.15 ps step set
by its 50 µm film), alone on the RTX 3090, steps in 29 s at 3.1 billion
updates a second, the GPU busy the whole time. Of its 227 µs a step, the
H and E updates take 94 and 91 µs, some 7 billion points a second each,
and the conductors' walls, lossy surfaces, sheets and the recording's
gather 15, 13, 6 and 9 µs. Preparing batches takes 66 µs of CPU a step,
hidden while the GPU steps the batch before.

Runs that share one GPU are not faster: two of that tag together take
67 s, and four some 48 s a run instead of 29. So the solver describes
its runs as filling a GPU (`"gpu": "whole"`), and a job service runs
them one at a time on each GPU, whatever its workers
([job service](../services.md)).
