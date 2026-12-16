# Nonlinear materials

Strong fields change some materials' response: a crystal doubles a
frequency, a Kerr medium's index grows with the intensity. The first step
models the instantaneous, isotropic case.

## The model

A normal material takes an optional `nonlinear` with `chi2` and `chi3`:

```json
{ "type": "normal", "epsilon_r": "2.2", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "nonlinear": { "chi3": "2e-22" } }
```

D gains ε₀(χ⁽²⁾E² + χ⁽³⁾E³) along E:

D = ε₀ε_r E + P_dispersion + ε₀χ⁽²⁾E² + ε₀χ⁽³⁾E³.

χ⁽²⁾ is in m/V and χ⁽³⁾ in m²/V², always SI, since no project unit fits
them, and both are constants. Each is a scalar: the polarization is along
E and depends on its magnitude only, which in 1D, with one polarization,
is all a tensor would add.

## In 1D FDTD

A nonlinear node joins the general update, which advances D and recovers
E from it. That recovery becomes a scalar equation,

a E + ε₀χ⁽²⁾E² + ε₀χ⁽³⁾E³ = b,

with a and b what the linear update divides and starts from. Newton's
method solves it from the linear solution, in a few iterations for
realistic fields. The **incremental** permittivity dD/dE then sets the
stable time step. If a strong field drives it below the lowest the step
allows, which a negative χ can do, the run stops and says so.

The nonlinear polarization stores energy, ε₀(⅔χ⁽²⁾E³ + ¾χ⁽³⁾E⁴), which the
energy books count as **stored**. It is not a loss: its work is left out of
the absorbed energy. It does move energy between frequencies, so an energy
balance holds over the whole run, not frequency by frequency, and the run
says so in a warning.

Two limits follow from the solver:

- A Kerr medium couples E_x and E_y (P ∝ |E|²E), which the two scalar
  systems of a [two-polarization run](two-polarizations.md) cannot. Runs
  that need both polarizations refuse nonlinear materials.
- Runs with them are nonlinear, so they are not combined linearly: no
  extrapolation, no combined drives in post-processing.

## Testing

In a medium with ε_r = 1 the harmonics are phase matched, and a weak
nonlinearity adds −(L/2c) d/dt(χ⁽²⁾E² + χ⁽³⁾E³) of the passing wave over a
length L. The solver matches that within 1 %, and the books close to
10⁻³ with nothing absorbed.

## Comparison

- **CST** offers instantaneous second- and third-order models, by an
  isotropic χ⁽²⁾ and χ⁽³⁾, the same model as ours, plus a dispersive Kerr
  model whose χ relaxes like a Debye term and a Raman model whose χ
  resonates like a Lorentz term.
- **Meep** takes an isotropic χ⁽²⁾ and χ⁽³⁾ per material, also
  instantaneous; its χ⁽³⁾ acts on |E|²E across components.
- **Lumerical** has χ⁽²⁾ and χ⁽³⁾ materials, and a χ⁽³⁾ with Raman
  response.

The dispersive Kerr and Raman responses are auxiliary equations for χ,
much like our Debye and Lorentz terms, and can follow. A vector χ⁽³⁾
coupling both polarizations needs the two systems solved together.
