# The 1D frequency-domain solver

`fdfd_1d` solves the 1D project one frequency at a time. It reuses the
FDTD's problem setup, grid, mesher and recording; only the stepping is
replaced by a tridiagonal solve.

## Discretization

With phasors of e^(jωt), E on the nodes and H in the cells, and each
cell homogeneous with complex ε and μ (dispersion terms evaluated at ω,
conductivities as σ/(jω)), the field across cell j is exactly
E = E_j cos(kζ) + C sin(kζ). H at either node, or at the center, follows
from E at both nodes, and continuity of H at every node gives

```text
α_{i−1} E_{i−1} − (α_{i−1} cos k_{i−1}h_{i−1} + α_i cos k_i h_i) E_i + α_i E_{i+1} = 0
α_j = k_j / (jωμ_j sin k_j h_j)
```

The usual second-order stencil, α = 1/(jωμh) and a diagonal of
α + jωεh/2, is its first two terms in kh: it lags by about (kh)²/24 per
cell. In the test slab, 10 mm of ε = 4 in 100 mm of vacuum at 20 cells
per wavelength, that was 0.07 in S₂₁ at 10 GHz, more than the FDTD's 0.01,
whose time and space errors cancel in vacuum at the Courant limit. The
exact stencil gives 4·10⁻¹³: the error left is rounding.

This is the transfer-matrix method of layered optics written as a sparse
system, which keeps fields at every node for monitors and probes, and
which carries over to 2D and 3D as a stencil, where it stops being exact.

## Boundaries

- **Open**: a ghost cell continues the face's cell, and the ghost node's
  E is the incident wave there plus the outgoing one, both with the cell's
  e^(−jkh) per cell. The face then reflects nothing at all; an FDTD's
  PML only approximates that.
- **Electric**: E = 0 at the face node.
- **Magnetic**: H = 0 beyond the face, which is the face row without its
  outer cell.

An incident wave enters through its face's ghost node, so the field is
total everywhere inside, as in the FDTD's total-field region.

## Recording

The FDTD's recording already works on phasors for its spectral outputs:
probes and monitors read a `Fields<Complex>` view, ports the outgoing wave
(E minus the own incident wave, over √η), and the energy balance the
losses at each node and cell. The FDFD gives the same view of its solved
fields, at the frequencies the plan asks for, so S-parameters, spectra
and balances are the same outputs with the same normalization: an FDFD
and an FDTD job of one project compare entry by entry.

The balance sums absorbed power over node and cell samples, so it is the
one result that depends on cell size: off by about (kh)²/100.

## Compared with others

- **CST**'s frequency-domain solver solves 3D tetrahedral or hexahedral
  meshes, so each frequency costs a large sparse solve; it samples
  adaptively or builds a reduced-order model to get a broadband sweep from
  few solves. A 1D solve costs microseconds, so we solve every point and
  need neither; adaptive sampling belongs with 2D and 3D.
- CST computes S-parameters per port mode, from the port's mode pattern.
  A 1D port has one TEM mode per polarization, so the same per-terminal
  S-matrix comes out; the port modes become real in 2D and 3D.
- **COMSOL** and **HFSS** are frequency-domain finite elements with
  adaptive mesh refinement. In 1D, an exact stencil makes refinement moot.
- **Lumerical**'s STACK solver and most thin-film tools use the transfer
  matrix directly; it gives reflection and transmission but no fields
  between layers without extra work, and no ports or balance.

## Limits

Only what is linear and time-invariant can be solved one frequency at a
time: time-varying and nonlinear materials, diodes and conversion stay
with the FDTD. Lumped elements, sources, space-varying, anisotropic and
lossy-metal materials, and periodic faces fit the method and can come
later; they are refused now.
