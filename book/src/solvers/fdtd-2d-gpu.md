# 2D FDTD on a GPU

`fdtd_2d_gpu`, the [2D FDTD](fdtd-2d.md) with its fields stepped on a
GPU through Vulkan compute (wgpu). It is a program of its own,
`odezva-fdtd-2d-gpu`, that the job service starts per job. Everything
but the step of the fields is the 2D FDTD's own code, so its settings,
mesh, ports, recording and results are the same; only the fields are
held in f32 on the GPU. Its results agree with the 2D FDTD's to about
10⁻⁶ of their largest values ([design](../design/fdtd-2d-gpu.md)).

It takes constant materials (averaged where they meet), perfect
conductors with conformal walls, every boundary, plane waves and
waveguide ports, probes, monitors, S-parameters, port signals and the
energy balance. Its capabilities leave out what it cannot step: materials
that vary in space or time, dispersion, loss tangents, nonlinearity,
lossy metal, lumped elements, Touchstone blocks, circuits, discrete ports
and sources. A run that needs them anyway, such as a Bloch-periodic run,
fails and says to run the setup with `fdtd_2d`.

It needs a GPU with Vulkan, Metal or DirectX 12; a run on a machine
without one fails and says so. It reads wgpu's `WGPU_*` environment variables: on WSL, whose
Vulkan driver (Mesa's Dozen) is not conformant and is hidden by default,
`WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` lets it use the GPU. It pays from about 10⁵ points: a large
run steps 4–6 times faster than on 12 CPU threads, a small one is spent
in meshing and port modes on the CPU, as on `fdtd_2d`.

It opens its GPU once per process and keeps it for the later jobs its
process serves ([solver programs](../design/solver-binaries.md#the-protocol)):
a small scattering job takes 1.5 s in a new process on WSL, where
finding the GPU takes most of it, and 0.2 s after that.

Its kernels are compiled without wgpu's checks of every index into a
buffer, as the [3D FDTD's](fdtd-3d-gpu.md#speed) are: every index they
form is in range by construction. With `ODEZVA_GPU_CHECKED` set, a run
keeps the checks, to rule out an index out of range.

## Settings

The [2D FDTD's](fdtd-2d.md#settings), all of them.
