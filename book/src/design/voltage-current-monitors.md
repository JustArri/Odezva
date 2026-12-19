# Voltage and current monitors

Status: designed (2026-12-19), to review. Item 4 of the
[roadmap](roadmap.md#4-fields); the 2D FDTD's last missing output.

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

- The outputs form gets **Voltage** and **Current** with full positions:
  `{ x, z }` in 2D and `{ x, y, z }` in 3D, as elements take them. Today
  output forms give positions and regions along z only in 2D and 3D;
  this design fixes that for probes and monitors too, since the same
  position fields serve all.
- The 2D canvas and the 3D view draw a voltage path as its edge path
  with an arrow from `position` to `end`, and a current loop as its
  rectangle with an arrow round it; both from the mesh once it exists,
  so the snapping shows.
- Results plot as probes do: the time signal, the spectrum, magnitude
  and phase, dB.

## Tests

- **A parallel-plate line** driven by a port, 2D and 3D: V between the
  plates matches E d of the mode, and V / I the line's impedance η₀ d / w,
  within 1 %.
- **A coaxial line** in 3D: V from inner to outer conductor and I around
  the inner give Z₀ = 60 ln(b/a) / √ε_r within 2 % at 20 cells across;
  I matches the surface current integrated around the inner conductor.
- **A wire in 2D** under a plane wave with E along it: I around the rod
  matches the series' current, ∮ of its H, within 2 %.
- **Ampère's law on the grid**: around a loop in vacuum with no current
  inside, I equals ε₀ d/dt of the E flux through it to rounding.
- **A discrete port**: a voltage monitor on its path gives the port's
  voltage to rounding.
- **Snapping**: ends between mesh lines move the lines, not the path;
  a loop's sides land on cell centers.
- **The GPU** gives the CPU's values within single precision.

## Phases

1. **The outputs and the FDTDs**: the two kinds in `odezva-core`, their
   checks and capabilities, the taps in the 2D and 3D FDTD on the CPU
   and the GPU, the recording, the mesher's breakpoints, tests as above.
2. **The GUI**: full positions in the outputs form for every kind, the
   paths and loops drawn in the 2D canvas and the 3D view, the plots.
3. **Line impedance from a path** for 2D and 3D waveguide ports, which
   `reference_impedance` and TDR refuse today
   ([ports](fdtd-2d-ports.md#impedance)): the port takes a voltage path
   across its face and refers S to V / I. Its own design, later.

## Not proposed

- **Polylines and curves**, for paths along a bend: an edge path along x,
  then y, then z covers the lines, slots and gaps that matter, and a
  script can sum several monitors.
- **Conduction current only**: around a wire in vacuum it is the total
  current; inside a dielectric, the energy balance and the current
  density monitor say more.
- **Power through a surface**, V I\*: a script multiplies the two
  spectra; the energy balance and port signals give power already.
