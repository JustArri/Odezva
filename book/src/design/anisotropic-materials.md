# Anisotropic materials

A crystal, a laminate or a wire medium responds differently to fields
along different directions. The first step models the common case: a
**diagonal** tensor, with the material's axes along the coordinate axes.

## The model

A normal material takes an optional `anisotropy` with `x`, `y` and `z`,
each giving any of `epsilon_r`, `mu_r`, `sigma` and `sigma_m`:

```json
{ "type": "normal", "epsilon_r": "2.2", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "anisotropy": { "y": { "epsilon_r": "2.5" } } }
```

Each value left out is the bulk value, so a uniaxial crystal states one
entry and the editor's single fields stay the material's defaults. The
values are expressions like the bulk ones and may vary in time and space.
Dispersion terms and loss tangents stay isotropic: they add to every axis.

E along an axis sees that axis's ε_r and σ; H along an axis sees its
μ_r and σ_m.

## In 1D

A wave along z has E and H in the x–y plane. The system with E along x
has H along y, so it sees ε_xx, σ_xx, μ_yy and σm_yy; the one with E
along y sees ε_yy, σ_yy, μ_xx and σm_xx. The z entries do nothing in 1D.

The run already holds [two systems](two-polarizations.md). With an
anisotropic material anywhere, they are fixed to x and y, whatever the
drives' polarizations, and each has its **own grid coefficients and
materials** on one shared mesh:

- the mesh resolves the slower axis in each material;
- both systems take one time step, the smaller of the two stable ones;
- each axis gets its own general points, loss points and balance rows.

A drive at angle β then drives x with cos β and y with sin β, and the
two axes travel at their own speeds: a slab of the right thickness is a
quarter-wave plate.

An anisotropic material may not touch an **open face**. The face's PML,
source plane and port reference all assume one wave impedance, and here
each axis would have its own. Padding of another material fixes it, as
for dispersive materials.

The **response** plot shows the bulk values. A per-axis curve can follow
if users need one.

## Comparison

- **CST**: the "Anisotropic" material type takes Epsilon (x/y/z) and Mu
  (x/y/z), a diagonal tensor, optionally in a solid's local or in
  cylindrical or spherical coordinates. Gyrotropic (Polder) ferrites and
  plasmas are separate dispersion models. We take the same diagonal form
  but keep it on the normal material, so turning it on keeps every other
  property and each axis need only state where it differs.
- **Meep** gives `epsilon_diag` and `epsilon_offdiag` (and the same for μ),
  a full symmetric tensor, with the susceptibilities anisotropic too.
- **openEMS** takes per-axis weighting functions for ε, μ, κ and σ, which
  is diagonal and may vary in space.
- **Lumerical** has diagonal anisotropy and a rotation by Euler angles or a
  grid of rotations, the off-diagonal form following from it.

A full tensor, a rotation and anisotropic dispersion can come later. They
need the cross coupling between E_x and E_y, which a 1D run with two
independent systems cannot express. 2D and 3D will need it anyway.
