# Lossy metal

Copper at 10 GHz has a skin depth of 0.66 µm. Meshing that inside a
conductor costs cells no wave elsewhere needs, so simulators describe a
good conductor by its **surface impedance** instead, and do not solve the
field inside it.

## The model

A material of kind `lossy_metal` takes a conductivity `sigma` and a
relative permeability `mu_r`, both constants:

```json
{ "type": "lossy_metal", "sigma": "5.8e7", "mu_r": "1" }
```

Where σ ≫ ωε the field decays within the skin depth δ = √(2/(ωμσ)), and a
metal much thicker than δ relates the tangential fields at its face by the
Leontovich condition E_t = Z_s (H_t × n̂), with

Z_s = √(jωμ/σ) = (1 + j)/(σδ).

The approximation holds for metal thicker than a few skin depths, and for
σ ≫ ωε₀. Below that, a normal material with `sigma` is the right model,
meshed finely enough.

## In 1D FDTD

Inside a lossy metal, E is zero, as in a perfect conductor, and H is held
at zero. A node on its face is **one-sided**: its permittivity and the
length it stands for come from the cell away from the metal only, and it
carries a surface current J = Y_s E with Y_s = 1/Z_s.

Y_s = √(σ/μ) (jω)^{−1/2} is not rational, so it is fitted. Over a band
from 10⁻⁴ of the highest frequency up to it, (jω)^{−1/2} becomes a sum of
r_k/(jω + p_k): three poles per decade, reaching a decade and a half past
each end, with residues by least squares on the relative error, which
stays below 10⁻³ in the band. Each term is a series R–L branch, so the face
is a sheet of parallel R–L branches, stepped by the trapezoidal rule like
any lumped sheet: unconditionally stable, and exact for the fitted
admittance. Below the band the fit stays finite where a metal's admittance
grows without bound; a metal is a near short there anyway.

The sheet's heat is the metal's row in the energy balance; its branches'
magnetic energy counts as stored.

A face may not share its node with a varying or dispersive material,
whose general update the sheet cannot join, nor with a lumped element.
Two metals, or a metal and PEC, that touch are a perfect conductor
between them.

## Comparison

- **CST** has a "Lossy metal" material type, by σ and μ, that the
  time-domain solver runs as a 1D surface impedance; its help states the
  same σ ≫ ωε₀ε condition and warns that thin or low-frequency cases need a
  normal material with conductivity. Ours is the same model.
- **HFSS** applies the same Leontovich impedance as a finite-conductivity
  boundary, with an optional surface roughness model.
- **openEMS** offers a conducting-sheet model for thin metal layers, which
  includes the field through the sheet's thickness.
- **Meep** has no surface impedance: metals are a conductivity or a Drude
  term, meshed.

A thin-sheet model (a metal layer thinner than δ, which transmits), and
surface roughness, can come later as their own options.
