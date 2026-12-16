# Current densities

Status: implemented in the 1D FDTD (2026-12-16).

A [current source](sources.md) is a sheet: its current flows on a plane.
Some drives are spread out instead: a phased line of sources, a radiating
volume, the current a model of an electron beam or a plasma carries. A
current density impresses J over a region, J(r) s(t), with a profile in
space and the excitation's signal in time.

## In the project

An excitation kind of its own:

```
kind
└── current_density { region: { min, max }, polarization: { angle }, density }
```

```json
{ "name": "beam", "signal": 0,
  "kind": { "type": "current_density",
            "region": { "min": { "z": "20" }, "max": { "z": "50" } },
            "polarization": { "angle": "0" },
            "density": "1000 * cos(PI * ($z - 35) / 30)" } }
```

- **`region`**: constant lengths, a box inside the domain with a length
  along every axis (`invalid_interval`, `outside_domain`). A current on a
  plane is a current source.
- **`polarization`**: the direction J points, from x towards y.
- **`density`**: J at the signal's peak, A/m², always SI: no project unit
  of current over length squared reads better. It may use `$x`, `$y` and
  `$z`, not `$t`: the signal gives its time, so a run stays a linear
  response to one signal, which spectra, S-parameter-free balances and
  combining runs need.
- Idle, while another excitation drives, it is not there, as a current
  source is open.
- Capability: excitation type `current_density`.

## In 1D FDTD

Each node in the region carries the current of its dual cell inside the
region, K = ∫ J dz (A/m), with J sampled in the middle of that part. The
region's ends are mesh breakpoints, so its end nodes take half cells. K
enters Ampère's law beside the curl of H, averaged over the step:

E⁺ = E<sub>free</sub> − cb·K̄,

and in dispersive, nonlinear or time-varying materials it adds −Δt·K̄ to
D's update, so a density can sit inside any material.

What it delivers, −Σ Ē·K̄ per step, is the run's injected energy. The
energy balance reads it as a source's V and I: I = Σ|K| times the signal,
and V the mean field against K weighted by |K|, so that V·I = −Σ E·K and
½ Re(V I\*) per frequency is what it delivers.

## Checks

- 1 mm of J carries what a current source of the same J·thickness does:
  E = η₀/2 · J·thickness, both ways.
- Uniform and linear profiles over 30 mm radiate the sum of their
  slices, −(η₀/2) J dz s(t − |z − z′|/c), within 1 %; the per-frequency
  residual stays below 1 % of the most delivered, and the totals close.
- Inside a lossy Debye slab, the totals close too.
- The model rejects flat regions, regions outside the domain and a
  density that uses `$t`.

## Comparison

- **CST** drives with discrete current sources on a curve and with
  imported near fields; impressed volume currents come from coupled
  simulations, such as its particle solvers.
- **Meep** sources are current densities over a volume, with an
  amplitude function of position: the same model.
- **openEMS** excites E or J over a box with weight functions of
  position, the same idea.

## Later

In 2D and 3D, a region of any shape and a direction that varies in space
too, as a vector J(r).
