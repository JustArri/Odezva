# 3D FDTD on a GPU

`fdtd_3d_gpu`, the [3D FDTD](fdtd-3d.md) with its fields stepped on a
GPU through Vulkan compute (wgpu). It is a program of its own,
`odezva-fdtd-3d-gpu`, that the job service starts per job. Everything
but the step is the 3D FDTD's own code, so its settings, mesh, materials,
recording and results are the same; only the fields are held in f32 on
the GPU, spectra and energies are summed in f64 on the CPU. Its results
agree with the 3D FDTD's to between 10⁻⁷ and 10⁻⁵ of their largest
values ([design](../design/fdtd-3d.md#on-a-gpu)).

It takes all that the 3D FDTD takes but lossy metal, elements, discrete
ports and sources, and Bloch-periodic runs: materials averaged
where they meet, that may vary in space and time, be dispersive or
nonlinear; perfect conductors with conformal walls, every boundary with
a convolutional PML on open faces, plane waves at any angle, waveguide
ports with port signals, probes, field monitors at frequencies and at
times, extrapolated stops, and the energy balance, but for what
dispersive materials absorb,
whose polarizations stay on the GPU. It needs
a GPU with Vulkan, Metal or DirectX 12; a run on a machine without one,
or whose grid needs a buffer larger than the GPU binds, fails and says
to run the setup with `fdtd_3d`. It reads wgpu's `WGPU_*` environment variables: on WSL, whose
Vulkan driver (Mesa's Dozen) is not conformant and is hidden by default,
`WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` lets it use the GPU.

## Settings

The [3D FDTD's](fdtd-3d.md#settings), all of them; `threads` sets the
CPU threads that sample monitors.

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

Points in materials that vary in time, are dispersive or are nonlinear
step on the GPU too, after the fixed update, as on the CPU. Their values
that change in time are evaluated on the CPU for a whole batch while the
GPU steps the one before, and sent with the sources' values. The energy
the stop checks counts such a point at its permittivity before the run,
and leaves out nonlinear energy, so a run stopping on energy decay may
end a check later or sooner than on the CPU.

## Speed

A dielectric sphere in an open box, 2 ns, on an RTX 3090 against 32
threads of a Ryzen 9 7950X3D, each run alone (`cargo test --release -p odezva-solvers-3d
speed -- --ignored --nocapture`, `CELLS` setting the cells per
wavelength):

| Cells per wavelength | Steps | `fdtd_3d` | `fdtd_3d_gpu` | Faster |
|---|---|---|---|---|
| 20 (0.53 M points) | 1477 | 3.1 s | 1.7 s | 1.8× |
| 30 | 2242 | 11.9 s | 2.2 s | 5.4× |
| 40 (2.5 M points) | 2953 | 33.9 s | 3.3 s | 10.3× |

The GPU opens on a thread of its own while the grid is built, which
hides the second WSL takes to find it, and a solve's runs share it. Of
the 40-cell run, the GPU steps for about 1.8 s, some 4 billion points a
second. The update moves some 85 bytes a point and step: each point's
place in the table of coefficients takes 16 bits where the table has
no more than 65 536 entries, 32 otherwise. The shape of its workgroups
changes it by less than 5 %; on small grids the step's many small
dispatches cost more than its points.
