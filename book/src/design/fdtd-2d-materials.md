# 2D FDTD materials

Status: agreed on 2026-12-16; built on 2026-12-16 ([solver](../solvers/fdtd-2d.md)). [As built](#as-built) lists where it differs.

Phase 2 of the [2D FDTD](fdtd-2d.md#phases): everything a 1D material
can be, in 2D. Phase 1 takes constant, isotropic, non-dispersive
materials and perfect conductors and refuses the rest; phase 2 takes

- materials that vary in **space** (`$x`, `$z`) and in **time** (`$t`),
  their dispersion terms included ([time-varying
  dispersion](time-varying-dispersion.md));
- **dispersion**: Debye, Lorentz and Drude terms, [loss
  tangents](loss-tangent.md) and [dispersion tables](dispersion-tables.md),
  both of which the core already fits to terms;
- **diagonal anisotropy** ([anisotropic materials](anisotropic-materials.md));
- instantaneous **χ⁽²⁾ and χ⁽³⁾** ([nonlinear materials](nonlinear-materials.md)).

Lossy metal stays out (see [Not in phase 2](#not-in-phase-2)).

## A shared crate

Both FDTDs read materials the same way, so that code moves to a crate of
its own, `odezva-fdtd`, before 2D uses it, as the 2D design decided:

| Moves | From 1D |
|---|---|
| Constants, `Property`, `Term` and their checks | `medium.rs` |
| `Materials::new`: properties as constants or runtime outputs, terms from dispersion, loss tangents and tables, a diagonal entry per axis | `medium.rs` |
| Sampling a material over space, time and the band for the mesh and the time step (`Medium`: smallest ε and μ, largest index, highest natural frequency) | `medium.rs`, with the regions given as points instead of z intervals |
| The general update of one point: flux advanced, field recovered, its terms, Newton for χ⁽²⁾ and χ⁽³⁾, the stability check | `general.rs`'s `Point` |

What stays per solver is where points are: 1D's `General` keeps its nodes
and cells, 2D gets the same over its components. The move is its own
commit with the 1D tests unchanged, so 2D starts from code 1D has
already proven.

## Three kinds of components

Phase 1 stores a value per point (ε, σ and the update's two coefficients),
and phase 2 keeps that loop as fast as it is. Each component falls in one
of three kinds by the materials its dual cell touches:

1. **Fixed**: constant, linear, non-dispersive materials, as in phase 1,
   with subpixel averaging.
2. **Fixed from space**: materials that vary in space only (no `$t`), are
   linear and are not dispersive. Their ε, μ and σ are evaluated once, at
   each subpixel sample, and averaged as constant ones are. A graded-index
   lens then costs nothing per step and is averaged at its curved edge.
   *(Proposed: 1D puts these in the general update; in 2D they would be
   most of a large graded structure's points.)*
3. **General**: a dual cell that touches a material that varies in time,
   is dispersive or is nonlinear. The point takes 1D's general update
   (D or B advanced, E or H recovered), so continuity under a jump in ε,
   the modulation's energy and the Newton recovery carry over unchanged.

General points are a list per component. The fixed loop steps every
point; then the general pass recomputes each listed point from the field
it had before the loop and the curl at it, and overwrites it. The pass
runs on the same threads, split by rows.

### Mixing at interfaces

A general point whose dual cell holds several materials takes each with
its **fill fraction**, as a 1D node between two cells takes each side by
its length: the terms of each material weighted, ε and σ averaged
arithmetically. *(Proposed, replacing the 2D design's "the material at
its center": a fraction moves the interface smoothly with the mesh, where
staircasing jumps; the harmonic part across the interface, which only
constant materials get, is what is lost.)*

## Anisotropy

Each component takes its own diagonal entry: Eₓ ε_xx, Eᵧ ε_yy, E_z ε_zz,
and Hₓ, Hᵧ, H_z the matching μ entries, conductivities and dispersion
terms alike. `Materials::new` already takes the axis a field lies along,
so 2D builds one set per axis. A diagonal tensor keeps TE_y and TM_y
apart, so nothing changes in how a run picks its systems. A full tensor
still waits.

## Nonlinear materials

The model stays the 1D one: the polarization lies along E and depends on
its magnitude, P = ε₀(χ⁽²⁾|E| + χ⁽³⁾|E|²) E.

- **TE_y** has Eᵧ alone, so it is exactly 1D's scalar case.
- **TM_y** has Eₓ and E_z at different points. Each recovers its own
  component by Newton, with |E|² taking the other component averaged
  from its four neighbors at the previous step. *(Proposed; Meep does
  the same averaging. The other component lags half a step, well inside
  what an instantaneous model claims.)*
- A run that steps both systems refuses nonlinear materials, as a
  two-polarization run does in 1D: |E| would couple them.

## Mesh and time step

- The mesher sizes cells from each material's largest index over space,
  time and the band (the 1D rule), not from its static ε. The samples
  are points inside the material: a grid over each object's box, kept
  where the object is what the point sees.
- The time step takes the smallest ε and μ any sample has, and the
  highest natural frequency a dispersion term adds, as in 1D, then the
  2D Courant limit. A general point checks at every evaluation that its
  values stay in the range the step allows and stops the run if not,
  saying where.

## Where they may not go

- **Open faces and the PML.** The PML continues each cell's material
  outward, which only constant, linear, non-dispersive materials survive.
  An open face crossed by any other is refused, naming the material and
  the face, as 1D refuses it.
- **Plane-wave box.** The total-field box's edges, two cells inside the
  open faces, must lie in one constant, linear, non-dispersive material:
  the incident wave comes from a 1D grid stepped in it. Phase 1 already
  requires one material there; it gains this condition.

## Not in phase 2

- **Lossy metal** needs a surface impedance on the faces of a
  staircased conductor, per component and per face direction. It belongs
  with conformal PEC, when conductors stop being staircased, and stays
  refused with that reason.
- **A full ε or μ tensor**, which couples TE_y and TM_y.

## Results

- Monitors and probes record D and B of general points from the point's
  own flux, and the polarization and magnetization of its terms, so the
  [monitor quantities](monitor-quantities.md) (energy densities, loss
  density with the polarization currents) hold in 2D. Phase 1 records P
  and M as zero.
- The energy-decay stop counts the energy the terms store and, for
  nonlinear points, the nonlinear energy, as 1D does. A run whose
  modulation pumps energy may never decay; it stops at its time limit.
- The `materials` diagnostic shows, per component, the ε (or μ) a fixed
  point averaged to and a general point's at time 0, and says which
  points are general.

## Tests

As the 2D design lists, each against 1D or analytic results:

- The 1D slab tests as 2D runs at 0°: a dispersive (Lorentz, Drude)
  slab, a loss tangent and a table, against the same 1D runs.
- A jump of ε in time: frequency and amplitude after it against the
  analytic result, in 2D as in 1D.
- A modulated grating, ε varying in x and t: its sidebands' frequencies
  and diffraction angles.
- Diagonal anisotropy: a uniaxial slab gives TE_y ε_yy and TM_y ε_xx
  and ε_zz, against the slab formula.
- χ⁽³⁾ in TE_y against the 1D harmonic test; a Kerr self-focusing
  check in TM_y for symmetry and energy.
- A graded-index region from `$x` and `$z`: fixed from space and the
  general update agree, and its averaged edge converges at second order.

## As built

- χ⁽²⁾ stays per component, P = ε₀χ⁽²⁾E² as in 1D; χ⁽³⁾ takes |E|²
  with the neighbors' average in TM_y. With no other component both are
  exactly 1D's.
- The energy stop counts general points' present ε and μ and the
  nonlinear energy, as 1D does; the terms' stored energy is not counted
  in either.
- General materials must lie strictly inside the total-field box, not
  only off its edges: outside it the grid holds the scattered field
  alone.
- Tests not written: the modulated grating, the Kerr self-focusing check
  (a beam needs a source the 2D FDTD does not have yet), the loss
  tangent and table slabs (their fits are the shared code 1D tests), and
  the second-order convergence of a graded region's edge. TM_y's
  neighbor average is exercised only at normal incidence, where E_z is
  0.
- The general pass runs on a pool of threads kept for the whole run
  (`odezva-fdtd`'s `pool`), each loop cut into about eight tasks per
  thread that threads take as they free up. It evaluates each point's
  ε (μ) and conductivity every step only where they can change in time.
  On a 442 000-point grid with 280 000 general points it costs about as
  much as the fixed update. Neither loop gains much past four threads on
  a laptop, where memory and power bound them, and taking every core made
  a step wait for whatever else ran: an automatic thread count takes one
  thread per 16 384 points and at most half the hardware threads.

## Order of work

1. Move the shared code into `odezva-fdtd`; 1D's tests pass unchanged.
2. Space-varying materials in the fixed loop, and the mesh and time
   step from sampled media.
3. General points in 2D: dispersion, loss tangents, tables, then time
   variation.
4. Diagonal anisotropy.
5. Nonlinear materials.
6. Monitors, the energy stop and the diagnostic; the capabilities list
   and the solver's book page.
