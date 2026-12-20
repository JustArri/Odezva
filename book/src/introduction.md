# Introduction

Odezva simulates electromagnetic fields. You describe a **physical problem**
as a project: materials, the objects made of them, the domain around them,
the sources that excite them and the results you want. A solver then runs it
and returns those results.

The project says nothing about numerics. There is no mesh, time step or PML
in it: those belong to the solver that runs it, so the same project can run
on different solvers. Odezva has six today, for one, two and three
dimensions:

- **1D FDTD** and **1D FDFD** (finite differences in the time and the
  frequency domain), for layered structures;
- **2D FDTD** and **3D FDTD**, each also on a **GPU**.

They handle time- and space-varying materials, dispersion, lossy metal,
anisotropic and nonlinear materials, lumped elements, diodes and circuits,
ports and S-parameters, field monitors and far fields, each solver as far
as its [capabilities](solvers/capabilities.md) say. Around them, a project
can sweep its parameters and optimize them against goals, and a job can be
split across GPUs and machines.

## What this book covers

- **Using Odezva:** how to start it, the services it consists of, and the
  GUI.
- **Projects:** every part of a project, what it means physically and what
  the model checks about it.
- **Solvers:** what solvers report about themselves, and how each works.
- **Running and results:** jobs, the results they produce, and how to
  script everything through the HTTP APIs or drive it from an agent over
  MCP.
- **Reference:** the project files.
- **Design:** how each part was designed and why, the problems met on the
  way, and the roadmap.

## Designed for scripts and agents

Everything the GUI does goes through two public HTTP APIs, each described
by an OpenAPI document. Scripts and agents use the same APIs, so nothing is
reserved for the GUI; the [MCP server](mcp.md) serves every operation as a
tool. Each service serves interactive API documentation at `/api/docs`.

## Conventions

- **Units:** you write numbers in the project's units (by default mm, GHz
  and ns). Results are always in SI units.
- **Names in `code`** are the identifiers the API and the project files use,
  such as `plane_wave` or `z_min`.
- **1D** means the z axis: positions give only z, objects are boxes that
  span an interval of it, and fields are transverse to it. **2D** means the
  x–z plane, uniform along y; **3D** uses all three axes.
