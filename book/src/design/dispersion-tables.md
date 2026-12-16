# Dispersion tables

Measured materials come as ε (or μ) at frequencies, not as Debye or
Lorentz terms. A dispersion table takes the data as it is and fits it to
poles a time-domain solver can step.

## What CST does

CST's *Dispersion List* (Materials › Dispersion › Dispersion List) takes
rows of frequency, ε′, ε″ (or tan δ) and a weight, typed or loaded from a
text file whose columns are separated by spaces, tabs, commas or
semicolons. It fits them either to a conductivity or to a *General Nth
order* model, a sum of first- and second-order terms. The user sets a
*Max order* (real poles plus twice the complex ones) and an *Error
limit*, the RMS of |ε_fit − ε|; CST searches orders until the error is
within the limit and shows the order used and the error reached.

Other tools do the same with different names: Lumerical fits optical
data with its multi-coefficient model (MCM) and shows the fit beside the
data; openEMS and Meep leave fitting to the user, taking only Lorentzian
terms. Vector fitting (Gustavsen and Semlyen) is the standard method.

## What we do

The same idea, as CST, with two differences:

- **Passivity is enforced.** A fit that gains energy at some frequency,
  even outside the data's band, makes a time-domain run grow. The fit
  checks −Im ε from a decade below the data to a decade above, and
  where it is negative fits the residues again with those frequencies
  held at zero loss, until none is left. CST does not say it does.
- **The fit lives in the model, not the project.** The project keeps the
  data; each model update fits it again and lists the poles, the order
  and the error with the material (`dispersion_table_fit`). A different
  solver can take the data or the poles. The conductivity fitting scheme
  is left out: `sigma` beside a table does that.

```json
{ "type": "normal", "epsilon_r": "1", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "dispersion_table": {
    "points": [
      { "frequency": 1e9, "real": 4.32, "loss": 0.083 },
      { "frequency": 2e9, "real": 4.29, "loss": 0.081, "weight": 2 }
    ],
    "max_order": 6, "error_limit": 0.01 } }
```

- `points` are numbers in SI, not expressions: Hz, ε′ and ε″ (positive
  for loss, ε = ε′ − jε″), and a weight, 1 by default. Like a field
  source's data, they are data, and an agent writes them directly.
- The fit is ε∞ + Σ rₖ/(jω − pₖ), with poles real or in conjugate pairs
  and ε∞ above 0. The lowest order from 1 up whose weighted RMS error is
  within `error_limit` is kept; past `max_order` (6 by default, 30 at
  most) the best fit found. The fit replaces `epsilon_r`.
- A table excludes dispersion terms and a loss tangent on its side
  (`conflict`). One that cannot be fitted, such as one with decreasing
  frequencies, is `out_of_range` with the reason.
- `magnetic_dispersion_table` is the same on μ.
- Solvers declare `dispersion_tables`.

## Fitting

`odezva-core`'s `vector_fitting` module fits any sampled response, so
Touchstone blocks use it too. Frequencies are scaled to the highest one.
Starting poles are lightly damped pairs spread logarithmically over the
data's band. Each of 12 iterations fits σ(s) = 1 + Σ r̃ₖ/(s − pₖ) with
σh = Σ cₖ/(s − pₖ) + d by real least squares and takes σ's zeros as the
next poles, unstable ones reflected. Residues and ε∞ follow by least
squares, then passivity as above. Rows are scaled by √weight.

## Solving

The 1D FDTD runs ε∞ as ε_r, each real pole as a Debye term,
Δ = −r/p and τ = −1/p, and each pair as one complex auxiliary
polarization: P′ = pP + ε₀rE, stepped by the trapezoidal rule,

P⁺ = αP + β(E⁺ + E), α = (1 + p Δt/2)/(1 − p Δt/2),
β = ε₀ r (Δt/2)/(1 − p Δt/2),

the pair adding 2 Re P to D. With p real this is the Debye update
already used. It is implicit, so poles do not limit the time step, and a
passive fit keeps the run stable. The books need nothing new: they read
the total polarization.

## Checks

- A Debye term and a Lorentz pair sampled at 200 points are found again
  within 10⁻⁶; a Cole–Cole response, not rational, is fitted within 1 %
  by six poles and stays lossy from 1 MHz to 1 THz.
- A table of a Debye term and a resonance fits with order 3, the
  lowest that meets its limit; a loose limit keeps order 1.
- In the 1D FDTD a slab described by such a table, electric or magnetic,
  matches the analytic slab within 1 % at 3, 5 and 8 GHz, and its
  energy books close.
- The response plots the fit beside the table's points, σ added to
  both, and gives the order and the error.
