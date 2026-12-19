# Voltage and current monitors

Status: phases 1 and 2 built (2026-12-19): the outputs, the 2D and 3D
FDTD on the CPU and the GPU, the outputs form, and the drawing in the 2D
canvas and the 3D view. Phase 3, line impedance for waveguide ports, is
[designed](port-line-impedance.md). Item 4 of the [roadmap](roadmap.md#4-fields); the 2D
FDTD's last missing output.

A **voltage monitor** records V = ∫E·dl along a path, a **current
monitor** I = ∮H·dl around a loop, both over time and as spectra, like a
probe. They give a line's voltage and current anywhere, not only at a
port: the impedance a source sees, a trace's current, the voltage across
a gap, a loop's current on a resonator.

## What others do

- **CST** has voltage monitors along a curve or between picked points,
  and current monitors on a closed curve, the total current ∮H·dl. Both
  give a time signal and its spectrum in the 1D results.
- **openEMS** has voltage probes (E along a line, axis-aligned, snapped
  to the mesh) and current probes (H around an axis-aligned box's
  rectangle), the most used outputs in its examples.
- **Tidy3D**'s microwave plugin has axis-aligned voltage and current
  integrals over its field monitors, for line impedance.
- **HFSS** has integration lines in its fields calculator, after the
  solve; ports use them for impedance.

## Decided

Chosen on 2026-12-19:

- **The path is an edge path from two points**, as elements and
  discrete ports take them: `position` and `end` snap to mesh lines,
  which the mesher puts through them, and the path runs along x, then y,
  then z. E lives on those edges, so V is an exact sum with nothing
  interpolated; a polyline would depend on interpolation and drift with
  the mesh.
- **The loop is an axis-aligned rectangle**, a region flat along one
  axis, as openEMS's current probe: its sides snap to the dual grid, where
  H lives, and I is the sum of H along the dual edges around it.
- **The current is the total current**, ∮H·dl, conduction and
  displacement together, as CST's current monitor gives it. On the grid
  that is exactly the D-flux change plus the conduction current through
  the faces inside the loop, Ampère's law as the update applies it.

## The outputs

```text
OutputKind::Voltage {
    position, end,          // Point<F>: { x, z } in 2D, { x, y, z } in 3D
    band?, conversion?,     // as a probe's
}
OutputKind::Current {
    region,                 // Region<F>, flat along one axis in 3D
    band?, conversion?,
}
```

- **V** = ∫E·dl from `position` to `end`, in V: the voltage of
  `position` over `end` in a static field, the same sign as an element
  on that path sees. Put `position` on the signal and `end` on ground.
- **I** = ∮H·dl around `region`'s rectangle, in A, counterclockwise seen
  from the flat axis' positive side: the current along that axis.
- Each gives a `TimeSignal`, as a probe does: the values on the solver's
  steps, their spectrum at the frequencies of interest, the absolute
  spectrum over `band`, and the conversion functions of `conversion`'s
  orders. Both are linear in the fields, so runs combine.

### In 2D

The structure is uniform along y, so:

- A voltage path lies in the x–z plane and sums E_x and E_z, the H_y
  system: V across a slot, a parallel-plate line, a coplanar gap. Its
  ends are `{ x, z }`.
- A current loop is a rectangle in the x–z plane (`region` with x and z,
  both of nonzero width) and sums H_x and H_z, the E_y system: the
  current along y in a wire or rod's cross-section, in A.
- E along y gives V/m, which a probe shows already; no voltage path runs
  along y.

### Checks

Refused before a run (`invalid_shape`, `unsupported`):

- In 1D: neither output; a probe of E or H gives the same there.
- A path whose two ends are one point, or a loop that is not flat along
  exactly one axis in 3D, or that is flat in 2D.
- A path or loop that leaves the domain.

Warned, not refused: a loop whose sides cut a conductor, which reads H
inside it, and a loop side within a cell of a conformal wall, where H is
the wall's approximation.

## How the FDTDs record them

The recording asks the solver for a new kind of tap:

```text
Placement::Path { position, end }    // the E edges, each with its dl
Placement::Loop { region }           // the H edges, each with its dl
```

The solver returns the edges' midpoints with their vectors dl (m) as a
grid of its own, and reads each edge's own component there, exactly where
Yee puts it, with weight 1 and nothing else. The recording forms Σ E·dl
or Σ H·dl per frame and goes on as for a probe: its time signal,
spectrum, band and conversion code serve as they are.

- **Snapping**: the path's ends take the nearest mesh lines, which the
  mesher puts through them as it does for elements (their
  `breakpoints`). The loop's sides take the nearest dual lines, cell
  centers, so its H edges are whole; its flat axis takes the dual line
  nearest it in 3D.
- **The plane wave's total-field box**: outside it the grid holds the
  scattered field, so edges there add the incident one, as monitors'
  points do. A path or loop crossing the box's face is right on both
  sides.
- **Bloch-periodic cells**: a path or loop stays inside the cell; one
  crossing a periodic face is refused, as it would need the phase-shifted
  copy.
- **The GPU solvers** read taps by index lists already, so the edges
  join those lists and no kernel changes; the sum runs on the CPU per
  frame, like the probes'.

Discrete ports measure their voltage on their own path today. The
voltage monitor's sum is the same code, so a voltage monitor on a
port's path gives the port's voltage.

## In the GUI

- The outputs form has **Voltage** and **Current** (built in phase 1),
  with positions on every axis of the project, as every output form
  already had.
- The 2D canvas and the 3D view draw the selected voltage path as its
  edge path, a dot at `position` and an arrow at `end`, and the selected
  current loop as its rectangle with an arrow along its first side, the
  way it runs (built in phase 2). While the mesh is shown they snap as
  the solver does, ends to the extent's nearest nodes, sides and the flat
  axis' plane to its nearest cell centers; without it they lie where the
  form puts them.
- Results plot as probes do: the time signal, the spectrum, magnitude
  and phase, dB.

## Tests

As built:

- **A coaxial line** in 3D, 3 mm inside 10 mm: |V / I| is 60 ln(10/3) Ω
  within 0.25 % at 40 cells per wavelength. The loop lies half a cell
  along the line from the path, so I lags V by the 1.9 ps the wave takes
  there, a phase linear in frequency, which the test checks too.
- **A rod in 2D** under a plane wave with E along it: I around it is the
  series' ∮H·dl along the same rectangle within 1.8 % from 2 to 9 GHz.
  That is the rod's current and the displacement current through the
  vacuum inside the loop, 40 % of it at 10 GHz for a loop 2 mm off the
  rod: the total current, as decided. Below 2 GHz the spectrum ripples
  up to 15 % about the series at any stop level, since the run ends
  before the rod's slow 2D tail does.
- **Ampère's law on the grid**: a loop in vacuum under a plane wave
  carries jωε₀ ∫E_y dA over the E_y nodes inside it within 0.3 %, the
  grid's dispersion.
- **A discrete port** in 2D: a voltage on its path is √R (a + b) of its
  waves to 10⁻¹⁵.
- **The model's checks**: 1D refused, a path from a point to itself, a
  thick loop and an end outside the domain.
- **The GPU** gives the CPU's values within 10⁻³ in 3D and 10⁻⁴ in 2D.

Planned but not written: a parallel-plate line's V / I in 2D, which has
no loop across an in-plane current, and the integrated surface current
against a loop's current, which the coax's surface test already ties to
the line's current.

## Phases

1. **The outputs and the FDTDs**: the two kinds in `odezva-core`, their
   checks and capabilities, the taps in the 2D and 3D FDTD on the CPU
   and the GPU, the recording, the mesher's breakpoints, tests as above.
2. **The GUI**: the paths and loops drawn in the 2D canvas and the 3D
   view; the plots are the probes'.
3. **Line impedance from a path** for 2D and 3D waveguide ports, which
   `reference_impedance` and TDR refuse today
   ([ports](fdtd-2d-ports.md#impedance)): each mode takes a voltage path,
   a current loop or both on its face, and S is referred to its line
   impedance or a given one ([design](port-line-impedance.md)).

## Not proposed

- **Polylines and curves**, for paths along a bend: an edge path along x,
  then y, then z covers the lines, slots and gaps that matter, and a
  script can sum several monitors.
- **Conduction current only**: around a wire in vacuum it is the total
  current; inside a dielectric, the energy balance and the current
  density monitor say more.
- **Power through a surface**, V I\*: a script multiplies the two
  spectra; the energy balance and port signals give power already.
