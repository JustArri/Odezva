# Recording outputs

Status: agreed and implemented (2026-12-15) in `odezva-runtime/src/recording`.
The 1D FDTD and the test solver record through it; their results did not
change (the FDTD's matched the old code to 10⁻¹⁴). The only change to the
project format is the new `energy_balance` output.

Outputs are defined once, for every solver: a probe, a field monitor at a
frequency or at times, S-parameters. Today the 1D FDTD records all of them
itself: `record.rs`, `spectral.rs` and the S-matrix assembly in its
`mod.rs`, some 800 lines, and the test solver builds the same result shapes
again by hand. A 2D or 3D FDTD, or a frequency-domain solver, would write
them a third and fourth time, each with its own small differences in
sampling, normalization and units. This design moves recording into one
shared layer that every solver uses, so that a new solver supplies only
what depends on its method, and a new output is written once.

## Where it can live

Not in the job service or the API. A solver's fields change every step
and live in its memory, possibly on a GPU: a 3D run of 10⁸ cells over 10⁵
steps cannot hand its fields to another process, or even copy them to the
host, every step. The shared part must run **inside the solver's process,
called by the solver**, and touch only the few values each output needs.

It is a module of `odezva-runtime`, `recording`, next to the solvers. A
remote worker links the runtime anyway, so it gets the same recording.

## Who does what

| The solver (method-specific) | The recording layer (shared) |
|---|---|
| Where its values live: staggered nodes and cells, a mesh, a matrix | When to sample: every step, at sample times, until the run stops, within size limits |
| Which of its points a probe position or a monitor region maps to, and how to interpolate there | Running Fourier transforms, at the solver's E and H times |
| E, H and σ at those points, now (time domain) or for this frequency (frequency domain) | The excitation signal's spectrum, from the same `Waveform` at the same times, and dividing by it |
| The incident and outgoing wave of each port mode, and each port's own impedance | Derived quantities: current density σE, power flow E × H, losses |
| When the run stops | S-matrix columns and assembly, renormalization to reference impedances |
| Its own diagnostics (mesh, materials) | Result types, units, grids and dataset names; the port and excitation diagnostics |

The rule: the solver answers "what is the field here, now"; the layer
decides what to ask, when, and what to make of the answers.

## Interface

### Mesh: where a solver can be sampled

Once per job, after meshing, the layer asks the solver's mesh for a **tap**
per probe and monitor, for its **exits**, and, for an energy balance, for
its **lossy** scalars:

```rust
enum Placement { Point(Point<f64>), Region(Option<Region<f64>>) }   // m

trait Mesh {
    /// The points for `placement` (one for a probe; for a region those
    /// inside it, or the nearest), as a result grid. Taps are numbered
    /// from 0 in the order planned; the solver keeps how to sample each.
    fn tap(&mut self, placement: &Placement) -> Result<Grid<Array>, String>;
    /// Every port mode, and every open face without a port.
    fn exits(&self) -> Vec<Exit>;       // Exit { kind: Port { terminal, reference_impedance } | Face(face), eta }
    /// Scalars where materials take energy: one component of E (or H) at
    /// a point, standing for a volume, shared between materials.
    fn lossy(&mut self) -> Vec<Lossy>;  // Lossy { magnetic, volume, shares, conduction, dispersive }
}
```

- The layer never sees the mesh. In the 1D FDTD a tap is a list of
  stencils (a node, or two neighbours with weights; H interpolated from the
  cells beside a node); on a GPU it would be an index buffer gathered in one
  kernel.

### Fields: what they are now

```rust
trait Fields<T> {           // T = f64 at a time step, Complex at a frequency
    /// E, H (Cartesian, SI) and σ at every point of a tap.
    fn sample(&self, tap: usize, frame: &mut Frame<T>);
    /// Each exit's outgoing power wave b, √W/m² in 1D, without the
    /// excited port's own incident wave.
    fn waves(&self, outgoing: &mut [T]);
    /// At each lossy scalar: the field, its conduction current (σE or
    /// σ_m H) and its polarization (P or μ₀M), at the field's time.
    fn losses(&self, losses: &mut [Loss<T>]);
}
```

- Components are Cartesian. A solver that stores one polarized scalar, as
  the 1D FDTD does, expands it in `sample`; the layer knows nothing of
  polarizations.
- How a solver finds b is its own business: in 1D the node's E less the
  incident E, divided by √η; in 3D a mode overlap integral. Given power
  waves, S-parameters are `b / a` whatever the method.

### Driving it

```rust
let plan = Plan::new(input, &mut mesh, frequencies)?;     // once per job
for terminal in terminals {
    let mut run = plan.time_run(terminal, Incident { amplitude, eta }, dt);
    run.step(&fields, Times { e: 0.0, h: -dt / 2.0 }, signal);   // the initial fields
    loop {
        // … update H, then E …
        run.step(&fields, Times { e: t, h: t - dt / 2.0 }, signal);
        if stop { break; }
    }
    let run = run.finish(stored_energy);   // outputs, diagnostics, S column
}
let s_matrices = plan.finish(&columns)?;
```

A frequency-domain solver solves each of `plan.solve_frequencies()` (the
sweep's and each frequency monitor's), driven by `cos(2πft)` times the
incident amplitude, and calls `run.at(frequency, &fields)`.

- `step` samples only the taps due: probes and frequency monitors every
  step, time monitors at their sample times.
- The solver passes the signal's value at E's time, the one it injected, so
  every spectrum is divided by a signal sampled exactly as the fields
  were. Each transform uses its own samples' times (E's or H's).
- Fourier transforms are running DFTs at the chosen frequencies, not FFTs:
  any frequencies, and no time series kept. Many series sampled together
  (the lossy scalars) share their phasors (`DftBank`).

### What stays with the solver

- When to stop, progress, cancellation, and the energy left in the domain.
- Its own diagnostics. `port_signals` and `excitation` move to the layer,
  which sees every port wave and the signal, so every time-domain solver
  offers them.

## Performance

- Taps are planned once: index and weight lists, contiguous buffers. A
  GPU solver gathers a tap's values in one kernel and copies only those.
- The layer accumulates on the host, from `Frame`s the solver fills. Large frequency monitors in 3D (10⁸
  points × frequencies) would rather accumulate on the device; the layer
  then hands the solver the accumulation weights (`e^{-jωt} Δt` per step)
  and receives the sums at the end. This is an extension point, not
  needed for 1D.
- Fourier transforms could sample every few steps instead of every step,
  as long as the top frequency stays well below the sampling rate. That
  changes results slightly, so it comes later, as an option.

## Energy balance

The first output written once on the layer, for every solver: **where the
power went**. For each run, over the frequencies of interest:

```
incident = to ports + radiated + absorbed + residual
```

- **Incident:** the excited port mode's or plane wave's incident power.
- **To ports:** the power each port mode takes away, |S_ij|² of the
  incident for port runs.
- **Radiated:** the net outward power through open faces without ports,
  from the power flow there.
- **Absorbed:** the power lost in materials, in total and per material.
- **Residual:** what the other terms do not account for. A few percent at
  most in a converged run; larger means too coarse a mesh or too short a
  run.

```
EnergyBalance {
    frequencies, incident, residual,      [f], W/m² in 1D
    port_terminals, ports,                [port mode, f]
    face_names, faces,                    [face, f]
    material_ids, materials,              [material, f], ids with names
    totals?: { unit, injected, ports, radiated, absorbed, stored, residual }   time domain
}
```

### How each term is computed

- **Ports and faces** take ½|b|² of their outgoing power waves. In 1D an
  open face is a port of the run's polarization, so its wave is E/√η, less
  the incident wave where the run's wave enters. A 3D solver would give the
  power flow through the face instead.
- **Absorbed** comes from the volume, as the power the material takes from
  the field, `½ Re(J* · E)` per frequency, where J is every current the
  material carries:
  - conductivity: J = σE, so `½ σ |E|²`;
  - magnetic conductivity: `½ σ_m |H|²`;
  - dispersion (Debye, Lorentz, Drude): the polarization current ∂P/∂t,
    whose phasor `jω P` the solver knows from its dispersion state. With
    `x(t) = Re(X e^{jωt})`, as results use, a lossy susceptibility is
    `χ = χ′ − jχ″` and the loss is `½ ω ε₀ χ″ |E|²` in a steady state.
  The layer sums these over each material's scalars, each split between
  the materials it touches as the solver says (in 1D by length, between
  the lossy cells beside a node).
- **Time-varying materials** exchange energy with whatever varies them:
  modulation can pump energy into the field. The balance then has a
  negative absorbed term or a residual above what the mesh explains. That
  is physics, not an error, and the output says so instead of hiding it.

### Cost and the format

- Absorbed per frequency costs one running transform per lossy scalar per
  frequency: trivial in 1D, a real cost in 3D, where it may become
  optional. The time-domain totals (from E·σE and E·dP/dt summed over the
  run, by the trapezoid rule for P) are cheap everywhere.
- `energy_balance {}` has no parameters and one result per run. Capabilities
  list it as `energy_balance`.
- The GUI plots each term against frequency as a share of the incident
  power, or as powers, and lists the totals.

## Decisions

1. **Power flow at one time.** Kept as before: FDTD's H half a step after
   E, each transformed at its own times.
2. **Absorption per frequency** always, for now.
3. **Plane waves** report each open face apart, so reflected and
   transmitted power are separate rows.
4. Every spectrum keeps being divided by the signal's; an energy balance's
   powers are therefore for `cos(2πft)` with the incident amplitude.
5. Time-varying materials are not special-cased: their work shows in the
   residual and the totals.
