# 3D FDTD ports

Status: proposed and built on 2026-12-17, to review; see
[As built](#as-built).

Phase 3 of the [3D FDTD](fdtd-3d.md#phases): waveguide ports in 3D,
with the S-parameters, reference planes and joint runs that
[2D ports](fdtd-2d-ports.md) have. A 2D port's modes live on a line; a
3D port's on a **cross-section** of the grid, so the mode solver becomes
a vector eigenproblem over a plane, and launching and measuring work on
planes instead of lines. Everything else (the mode frequency, the basis
of profiles across the band, measuring by shape with per-frequency
factors, electric walls around a region) follows 2D's design.

What this phase gives users: S-parameters of rectangular, circular and
ridged waveguides, coaxial lines, microstrip and other planar lines,
dielectric guides and fibers, and periodic cells at normal incidence.

## A port in 3D

```json
{ "name": "in", "signal": 0,
  "kind": { "type": "waveguide_port", "face": "z_min",
            "region": { "min": { "x": "-4", "y": "-2" },
                        "max": { "x": "4",  "y": "2" } },
            "modes": [ { "type": "eigenmode", "number": 1 },
                       { "type": "eigenmode", "number": 2 } ],
            "reference_plane": "10" } }
```

| Field | 3D |
|---|---|
| `face` | any of the six |
| `region` | optional `{ min, max }` with exactly the face's two tangent axes (x and y on z faces, y and z on x faces, z and x on y faces): the rectangle of the face the port takes. Absent, the whole face |
| `modes` | at least one; each a terminal |
| `reference_plane` | as in 1D and 2D |
| `reference_impedance` | not in phase 3 |

- **`eigenmode { number }`**: the `number`-th mode (from 1) of the
  cross-section by falling effective index at the mode frequency. 3D
  modes are hybrid, so there is no `system`: it is required in 2D and a
  `dimension_mismatch` in 3D.
- **`tem { polarization }`**: on a face whose first mode is degenerate
  (a homogeneous periodic cell, a square guide), the combination of the
  modes degenerate with mode 1 whose E points most along the angle, from
  the face's first tangent axis towards its second (x towards y on z
  faces, y towards z on x faces, z towards x on y faces). Elsewhere it
  is mode 1. Modes in one place must be perpendicular, as in 1D. In a
  closed box every TEM mode's mean E is 0, as the potential is constant
  on each conductor's closed outline, so a degenerate set (two
  conductors in one shield) gives an angle nothing to go by: the mode
  takes the combination its voltage path sees most, apart from the
  port's modes before it, and without a path the run is refused. Paths
  from each conductor to the shield give each its own mode, as CST's
  multipin ports do.
- **Degenerate modes** (equal effective index to 10⁻⁶) are turned
  within their set so that the first has its mean E along the first
  tangent axis and the next is orthogonal to it, so profiles repeat
  between runs; CST lets a polarization angle fix them, which `tem`
  gives here.
- Regions on one face may not overlap (`port_conflict`), must lie inside
  the face (`outside_domain`), and run forward (`invalid_interval`);
  the face must be open (`boundary_mismatch`). A mode listed twice in
  one place is a `port_conflict`.

## The mode solver

On the grid's own plane, with the grid's own operators, so a mode is an
exact mode of the discretized guide:

1. **The plane**: the node plane three cells inside the face, across the
   region or the face. Tangential E (E_t) and normal H lie on it,
   tangential H and normal E half a cell inward; each takes the
   material the main grid gives it there.
2. **The eigenproblem**: with a wave e^{−jβn} along the inward normal n
   and tangent axes (u, v), Gauss's law, ∇·(εE) = 0, eliminates E_n, and
   E_t solves A E_t = κ² E_t:

   κ² E_u = ω̃² μ_v ε_u E_u − μ_v D'_v (μ_n⁻¹ C E) + D_u (ε_n⁻¹ D'·(εE)),
   κ² E_v = ω̃² μ_u ε_v E_v + μ_u D'_u (μ_n⁻¹ C E) + D_v (ε_n⁻¹ D'·(εE)),

   with C E = D_u E_v − D_v E_u (the normal H's circulation), D and D'
   the grid's differences onto cells and onto nodes, ω̃ and κ the grid's
   frequency and normal wavenumber as in 2D. E_t in a conductor is held
   at 0, as is E_n (ε_n⁻¹ = 0). A is real and not symmetric for
   inhomogeneous faces; for lossless faces its eigenvalues are real.
3. **Solving**: the modes nearest a shift σ just above the largest
   ω̃²εμ of the face are the largest κ², which shift-and-invert Arnoldi
   finds: (A − σ)⁻¹ from a banded LU (unknowns ordered along the
   plane's shorter axis), a few dozen Krylov vectors, the small
   Hessenberg matrix's eigenvalues by Francis QR. A 100 × 100 face
   factors in about a second; no new dependency.
4. **Ends**: electric walls at the region's edges and at open faces'
   edges, magnetic or periodic closures at magnetic or periodic faces
   (Floquet order 0 is then mode 1), as in 2D. A region's edge moves
   out by up to three nodes to the first line whose tangential E the
   grid holds (a conductor's wall, or E the walls close whole): a region
   drawn on a guide's inner surface then ends where the grid's guide
   does, which on the staircase may be a node further out. Such an edge
   is the structure's wall, so the warning about power near the
   region's own walls leaves it out.
5. **Fields from E_t**: the mode's tangential H follows without its
   normal fields, h_t = n̂ × (K E_t)/(ω̃κ) with K = ω̃² ε − Cᵀ μ_n⁻¹ C, so
   its power is E_tᵀ W K E_t / (2ω̃κ), W the faces' areas.
6. **Losses**: a face with conductivity is refused in phase 3, as in
   2D.

## Frequencies, launching and measuring

As 2D's: the launch is the profile at the mode frequency, entering
through a TF/SF plane two cells inside the face (or a rectangle of it)
from a 1D grid whose wavenumber is the mode's κ. The measurement is the
overlap on the measuring plane, E_t on it and H_t the mean of the two
cell planes beside it, with profiles at `port_mode_samples` Chebyshev
frequencies. The overlaps on E are taken with W K u and those on H with
W u, for the mode's shape u at each sample, and per frequency multiplied
by the factors that make them unit power: both shapes change smoothly
across the band, so the interpolation never meets 1/κ. Modes are
followed across the band by their overlap with the launch profile, not
by number, so crossings in inhomogeneous guides keep each terminal one
mode.

β(f), the cutoff and the factors come from κ² interpolated over the
samples in ω̃² (exact for a homogeneous filling, where κ² is linear in
ω̃²), instead of a solve per frequency point.

## Walls near ports

Conformal walls are a Yee grid in e = (ℓ/Δ) E with ε Δ/ℓ on each cut
edge and μ A/(ΔΔ) on each cut face ([walls](fdtd-3d.md)), so the mode
solver takes those media: a tangential E's ε over its edge's share, the
H across it times its face's open share, and alike for E_n and H_n.
The mode is then exact on the conformal guide. The port launches and
measures the grid's E times its share, and its TF/SF corrections onto a
wall's H use the wall's terms. Between the face and the measuring plane
the cuts must not change, as the media must not.

An earlier build kept the staircase in a slab around each port instead.
That transition could either keep the energy or keep a TEM field's curl
across it, not both: one way lost 0.75 % of the power in a coarse
coaxial line, the other reflected 20 %.

## The GPU

The launch's corrections are plane-wave corrections with a 1D grid per
driven mode, and the measurement reduces each mode's weights against
the measuring planes on the GPU, reading back a handful of overlaps per
step instead of the planes (as built, the planes are read back; see
below).

## Not in phase 3

- `reference_impedance` and line impedances, designed since
  ([line impedance](port-line-impedance.md)).
- Ports in lossy, dispersive, varying or nonlinear media at the face.
- Extrapolation of the stop, which came later
  ([solver](../solvers/fdtd-3d.md#stopping)). Port signals and the
  energy balance came right after the ports, as in 2D
  ([solver](../solvers/fdtd-3d.md#energy-balance)).

## Tests

- **Rectangular waveguide**: TE₁₀'s κ² and the next cutoffs against the
  discrete closed form; |S₁₁| below −40 dB and S₂₁ = e^{−jβL} along a
  straight guide over a band from near cutoff.
- **Coaxial line**: the TEM mode's κ² = ω̃²εμ and its impedance against
  ln(b/a)η/2π within the staircase's error.
- **Dielectric slab loaded guide**: a partly filled rectangular guide's
  TE₁₀ index against the transverse resonance.
- **Square guide**: a degenerate pair, turned to x and y; `tem` at 45°.
- **A step**: |S₁₁|² + |S₂₁|² = 1 within 1 % in a lossless guide.
- **CPU and GPU agree** on a port run.

## As built

- **The GPU** gathers each mode's measuring planes after every step and
  reduces them on the CPU in f64, rather than on the GPU: a few
  thousand values a step for the tests' faces. Reducing them on the GPU
  belongs with the faster update. Launched modes are 1D grids of the
  GPU's, beside the plane waves', and their corrections join the plane
  waves' per target.
- **The coaxial test** checks the TEM mode's S-parameters, not its line
  impedance: η is the wave impedance until voltage paths come with
  phase 5's monitors.
- **Staircased edges**: building the coaxial test found that the
  staircase (`subpixel` 1) left the inner conductor's surface nodes
  without charge, and the line without a TEM mode; an E is now held only
  when its whole edge is in conductors ([pitfalls](pitfalls.md)).
- **Conformal walls** lose about 1 % of a coaxial line's power at 2.4
  cells of inner radius, a property of the walls, not of the ports
  ([pitfalls](pitfalls.md)).
- **Probes** between a port's face and its launch plane read only the
  scattered field there: the port's incident field is not added back.

Tests, all under 3 s:

- a straight rectangular guide: |S11| below 10⁻⁴ and S21 the grid's
  e^{−jβL} to 10⁻⁴;
- a square guide: the TEM pick at 45° splits evenly into the degenerate
  pair, turned to x and y, to 10⁻⁵;
- a filled stretch of guide: |S11|² + |S21|² = 1 to 2·10⁻⁴, |S11| within
  3 % of the matched lines (first order in the cell);
- a coaxial line: staircased, exact to 10⁻⁵; with conformal walls,
  within their loss;
- the GPU's S-matrix against the CPU's to 10⁻⁶.

## For review

1. **`system` optional in eigenmodes**, required in 2D and refused in
   3D, rather than a separate 3D mode type.
2. **`region` as a rectangle of the face's tangent axes** in 3D, while
   2D keeps its span along the face.
3. **The mode solver takes the conformal walls' media**, rather than a
   staircased slab around each port.
4. **Degenerate modes turned to the tangent axes**, and `tem` picking
   the combination along an angle.
