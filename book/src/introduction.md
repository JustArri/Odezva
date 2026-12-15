# Introduction

Odezva simulates electromagnetic fields. You describe a **physical problem**
as a project: materials, the objects made of them, the domain around them,
the sources that excite them and the results you want. A solver then runs it
and returns those results.

The project says nothing about numerics. There is no mesh, time step or PML
in it: those belong to the solver that runs it, so the same project can run
on different solvers. Today Odezva has one solver, a one-dimensional
finite-difference time-domain (FDTD) solver, which already handles time- and
space-varying materials, dispersion, ports and S-parameters.

## What this book covers

- **Using Odezva:** how to start it, the services it consists of, and the
  GUI.
- **Projects:** every part of a project, what it means physically and what
  the model checks about it.
- **Solvers:** what solvers report about themselves, and how the 1D FDTD
  solver works in detail.
- **Running and results:** jobs, the results they produce and how to script
  everything through the HTTP APIs.

## Designed for scripts and agents

Everything the GUI does goes through two public HTTP APIs, each described
by an OpenAPI document. Scripts, agents and a future MCP server use the same
APIs, so nothing is reserved for the GUI. Each service serves interactive
API documentation at `/api/docs`.

## Conventions

- **Units:** you write numbers in the project's units (by default mm, GHz
  and ns). Results are always in SI units.
- **Names in `code`** are the identifiers the API and the project files use,
  such as `plane_wave` or `z_min`.
- **1D** means the z axis: positions give only z, objects are boxes that
  span an interval of it, and fields are transverse to it.
