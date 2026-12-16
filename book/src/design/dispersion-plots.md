# Plots of dispersive fits

A loss tangent is given at one frequency and run as 12 Debye terms. A
user who types FR-4's 4.4 and 0.02 at 1 GHz should see what the solver
will make of it across the band: whether the fit meets the datasheet at
1 GHz, how far it holds, and what the conductivity adds. Dispersion terms
typed by hand deserve the same look.

## What other tools do

- **CST** draws, in the material dialog's dispersion page, the fitted
  model's ε′ and ε″ (or tan δ) over a frequency range, with the user's
  data points as markers, for its "Dispersion fit" and tan δ lists. It
  marks the frequencies of interest.
- **HFSS** plots a "Djordjevic–Sarkar" material's ε′ and tan δ over
  frequency in its material editor.
- **Meep** and **openEMS** have no material plots; users plot their
  susceptibilities themselves.

## The request

`GET /api/projects/{id}/materials/{material_id}/response` returns, from
the project's current definition (edits not yet in the model included):

| Field | Holds |
|---|---|
| `frequencies` | Hz, increasing |
| `epsilon_r`, `mu_r` | complex, e^{jωt} (ε = ε′ − jε″): what solvers run, ε∞ with the dispersion terms or the loss tangent's Debye fit, and −jσ/(ωε₀) (σ_m for μ) |
| `epsilon_r_model`, `mu_r_model` | with a loss tangent, the Djordjevic–Sarkar model its fit stands for |
| `targets` | each loss tangent's real part and tan δ at its frequency |
| `warnings` | why a side has no response: a property that varies, a missing value, a loss too large to fit |

Query: `start` and `end` in the project's frequency unit (by default the
frequencies of interest, or f₀/100 to 100 f₀ when they are invalid),
`points` (2 to 2000, 201 by default) and `spacing` (`log` by default when
the range spans a decade). Each target frequency in the range is added
to the grid, so the given values sit on a sample. PEC is refused, since
it has no ε.

It is an editor request, not a result: it describes the project, and
needs no job. Agents read it to check a material before running.

## The GUI

The material editor shows a **Response** section under the dispersion
settings: the real parts and the loss over frequency, log-spaced, with
the fit solid, the model dashed and the given values as markers. Loss
shows as tan δ by default for a loss tangent, and as the imaginary part
ε″ (μ″) otherwise: a Lorentz term takes ε′ through 0, where tan δ has a
pole that hides the resonance. μ_r is left out when it is 1 everywhere.
It follows edits at once.

## Where we differ

- **One request for every material**, not only fitted ones: a Drude metal
  or a Lorentz term typed by hand gets the same plot, so a sign or unit
  slip shows before a run.
- **Conductivity included.** The curve is what the solver sees, not the
  dispersion alone; a lossy FR-4 with σ shows its loss rise toward DC.
- **From the definition, not the model.** The model holds only the
  materials something uses; the editor should show a material while it is
  being made.

## Tests

- FR-4 with a loss tangent: the fit meets 4.4 and 0.02 at f₀ exactly, stays
  within 10⁻³ of the model over the frequencies of interest, and f₀ is on
  the grid.
- A Debye and a Lorentz term with σ, against the formulas at a frequency.
- A varying ε_r: no ε response, a warning, μ_r still there.
- Bad ranges, point counts, PEC and unknown materials are refused.
