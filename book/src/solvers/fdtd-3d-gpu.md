# 3D FDTD on a GPU

`fdtd_3d_gpu`, the [3D FDTD](fdtd-3d.md) with its fields stepped on a
GPU through Vulkan compute (wgpu). It is a program of its own,
`odezva-fdtd-3d-gpu`, that the job service starts per job. Everything
but the step is the 3D FDTD's own code, so its settings, mesh, materials,
recording and results are the same; only the fields are held in f32 on
the GPU, spectra and energies are summed in f64 on the CPU. Its results
agree with the 3D FDTD's to between 10⁻⁷ and 10⁻⁵ of their largest
values ([design](../design/fdtd-3d.md#on-a-gpu)).

It takes all that phase 1 of the 3D FDTD takes: constant materials
(averaged where they meet), perfect conductors, every boundary with a
convolutional PML on open faces, plane waves at any angle, probes, and
field monitors at frequencies and at times. It needs a GPU with Vulkan,
Metal or DirectX 12; a run on a machine without one, or whose grid needs
a buffer larger than the GPU binds, fails and says to run the setup with
`fdtd_3d`.

## Settings

The [3D FDTD's](fdtd-3d.md#settings), all of them; `threads` sets the
CPU threads that sample monitors.

## On the GPU

The fields, ψ of the PML and the plane waves' 1D grids all stay on the
GPU, so a step sends only each wave's source value and reads back only
what the recording samples. Steps run in batches of 64: the GPU steps a
batch, gathering after each step the values the probes and monitors read
and summing the energy where the stop checks it, while the CPU records
the batch before. Each component's update is written out for its axes
when the run starts, with its PML terms only where its axes have PML.

## Speed

A dielectric sphere in an open box, 2 ns, on an RTX 3050 against 12 CPU
threads (`cargo test --release -p odezva-solvers-3d speed -- --ignored
--nocapture`, `CELLS` setting the cells per wavelength):

| Cells per wavelength | Steps | `fdtd_3d` | `fdtd_3d_gpu` | Faster |
|---|---|---|---|---|
| 20 (about 0.9M points) | 1477 | 17.0 s | 2.6 s | 6.5× |
| 30 | 2242 | 58.9 s | 6.2 s | 9.4× |

Of the GPU's time, 0.7 s and 1.3 s go to meshing and averaging the
materials on the CPU. The update moves some 100 bytes a point and step
and runs at about half the card's memory bandwidth; the shape of its
workgroups changes it by less than 5 %.
