# 2D FDTD conductors and lossy metal

Status: decided on 2026-12-16 (designed and built autonomously, at the
user's request); the lossy metal the [2D materials](fdtd-2d-materials.md)
left out, and the conformal perfect conductors the [2D FDTD](fdtd-2d.md)
put off for it.

The 2D FDTD staircases perfect conductors: an E component inside one is
held at 0, so a curved or slanted wall moves by up to a cell and its
resonances shift with the mesh, at first order. A
[lossy metal](lossy-metal.md) needs its surface impedance on the wall
itself, which a staircase does not have. This page puts the wall where
the geometry says, in both systems, and then gives it an impedance.

## Where the wall is

The wall is the boundary of the conductors as the samples see it: an E
component's point is inside a conductor when the material there is one,
as now. What changes is what the components next to the wall see.

- **TM_y** (E_x, E_z, H_y): each H_y cell is a contour of four E edges.
  A conductor cuts it into an open part, of area A, and a wall segment.
  Faraday's law over the open part (Dey and Mittra) gives

  μ A ∂H_y/∂t = ℓ_x⁺ E_x⁺ − ℓ_x⁻ E_x⁻ − ℓ_z⁺ E_z⁺ + ℓ_z⁻ E_z⁻ − ℓ_w E_w,

  with ℓ each edge's length outside the conductors and E_w the field
  along the wall segment of length ℓ_w (0 on a perfect conductor). An
  edge wholly inside is held at 0, as now; an edge partly outside is
  stepped as any other, its value standing for its open part.
- **TE_y** (E_y, H_x, H_z): E_y lies along the wall. An H edge between a
  node outside the conductors and one inside crosses the wall at a
  distance d from the outer node; the difference of E_y along it is
  taken to the wall,

  μ ∂H_x/∂z-term = (E_w − E_y,out) / d,

  with E_w the field on the wall (0 on a perfect conductor), instead of
  (0 − E_y,out)/Δ. This is the dual of the TM_y contour: the H edge is
  cut where the H_y cell was.

Lengths and areas come from 32 samples along each edge and over each
cell; the crossing distance d is found by bisection along the edge to
10⁻⁶ of it. With `subpixel` at 1 the walls are a staircase, as before:
d is the whole edge and A the whole cell.

## Stability at the same time step

Small open parts make large coefficients. Both systems keep the time
step of the uncut grid by Gershgorin's bound: the Courant step is stable
while each row of the update's matrix, the sum of its coefficients'
magnitudes times the step, stays under 4 (it is 4 at the uncut limit).

- **TM_y**: a cut H_y cell's row is the sum over its open edges of
  2 b_H ℓ b_E/Δ. Its open area A is floored where that row would pass
  0.95 · 4, so A is as small as the geometry allows and no smaller.
- **TE_y**: a cut H edge belongs to the row of its outer E_y node. The
  node's uncut edges take their share of the bound first; what is left
  is split among its cut edges, and each distance d is floored where its
  coefficient would pass its part. At the Courant step of 0.95 that floor
  is about 0.4 of the edge, which moved the wall by up to that much.
  So where d would be floored and is under half the edge, the node is
  **held at 0** instead, as if the wall ran through it, and the edges
  into it from outside become cut edges reaching to the true wall beyond
  it (or ending at the node when the wall is not within another edge).
  Longer than an edge, they need no floor; the walls are found again
  with the held nodes, up to three rounds. On a rod 10.5 cells in radius
  44 nodes are held and no floor is left.

A first build floored A at the largest open share of the cell's edges
(Benkler, Chavannes and Kuster) and d at half a cell. Both are stable,
but the area floor alone left a conducting cylinder's scattering width
11 % off in TM_y at 30 cells per wavelength, as bad as the staircase; the
Gershgorin floors bring it to 0.7 %.

## Lossy metal

A lossy metal is a perfect conductor whose wall carries the
[surface impedance](lossy-metal.md) Z_s = √(jωμ/σ): E_w = Z_s H_t, with
H_t the magnetic field along the wall, which in both systems is the H
component next to it (H_y in TM_y, the cut H_x or H_z in TE_y). So both
systems add, to the H components at the wall, a term in Z_s times their
own value: TM_y −(ℓ_w/(μA)) Z_s H_y, TE_y −(1/(μd)) Z_s H_x.

Z_s is not rational. With the fit 1D already has, (jω)^(−1/2) ≈
Σ r_k/(jω + p_k), Z_s = √(μ/σ) jω (jω)^(−1/2) becomes

Z_s ≈ √(μ/σ) (R∞ − Σ r_k p_k/(jω + p_k)), R∞ = Σ r_k,

a resistance and a sum of first-order memories ψ_k, each with
∂ψ_k/∂t = −p_k ψ_k + H. The resistance is stepped implicitly (H at the
mean of the two steps) and the memories by the trapezoidal rule, so the
term stays passive and stable at any time step, as the 1D sheet does.
The fit's relative error, below 10⁻³ in the band, carries over.

Where 1D puts the admittance on an E node (the 1D wall is a node), 2D
puts the impedance on H, because in 2D the wall lies between grid
points and only the H components see it. Each gives the perfect
conductor back at σ → ∞.

## Balance and diagnostics

- The metal's balance row is the power its walls take,
  Σ ½ Re(E_w H_t\*) ℓ_w per wall segment, from the same running
  transforms as the other materials: H_t at the mean of the step's two
  values, the time E_w is taken at. The memories' energy counts as
  stored.

## Where a metal may be

As in 1D: a wall may not cut a component that is general (varying,
dispersive or nonlinear), whose update the conformal one cannot join;
such a run fails and names the material. Two conductors that touch are
one conductor between them; a lossy metal and a perfect conductor that
touch take the perfect conductor's wall where they meet. A lossy metal
may not reach an open face or the plane waves' box.

## Tests

- **A PEC cylinder**, 20 mm across, scattering a plane wave in an open
  domain: its scattering width over 2–9 GHz against the series. With H
  along the axis the staircase is 27 % and 11 % off at 15 and 30 cells
  per wavelength and the conformal walls 1 % and 0.7 %; with E along it
  the staircase's 11 % and 5.5 % become 2.6 % and 0.67 % (5 % and 2 %
  while the floors moved the wall).
- **The field beside a wall**: |H| at the nodes around that rod, E along
  it, against the series: within 5.1 % of the peak in the first cell and
  3.1 % in the next (13 % and 5.8 % with the floors).
- **A lossy metal plate** at normal incidence in a periodic cell, both
  systems, σ = 10⁴ and 5.8·10⁷ S/m: its balance row within 1 % of
  1 − |R|² with R from Z_s, the residual below 10⁻³ of what comes in.
- **Stability**: a PEC and a lossy metal square turned by 17° in a
  periodic cell, both systems, run some 10⁵ steps; the field's tail stays
  below 10⁻⁶ of its peak.

Still to add: a circular cavity's resonances against the zeros of J_n
and J_n′, and a lossy parallel-plate line's attenuation against
Re(Z_s)/(η a).

## Where we differ

- **CST** runs lossy metal in the time domain as a surface impedance on
  its conformal (PBA, FPBA) mesh, as here; its "Lossy metal" is the same
  model, with the same validity limits.
- **Meep** has no conformal PEC and no surface impedance; metals are
  conductivities or Drude terms, meshed, with subpixel averaging.
- **Lumerical** uses conformal mesh refinement for metals, with the
  metal's permittivity meshed inside.
- **openEMS** uses conducting sheets and fine meshing near metal edges.
