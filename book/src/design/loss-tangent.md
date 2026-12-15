# Loss tangent

Status: agreed and implemented (2026-12-15), in
`odezva-core/src/data/material/loss_tangent.rs`; the magnetic loss
tangent was added the same day.

Datasheets give a dielectric as ε_r and tan δ at one frequency: FR-4 is
4.4 and 0.02 at 1 GHz. Today that has to be turned by hand into σ, which is
right at one frequency only, or into dispersion terms. This design lets a
normal material take the datasheet values directly.

## In the project

```
NormalMaterial
├── epsilon_r, mu_r, sigma, sigma_m
├── electric_dispersion, magnetic_dispersion
└── loss_tangent?            { tan_delta, frequency }
```

```json
{ "type": "normal", "epsilon_r": "4.4", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "loss_tangent": { "tan_delta": "0.02", "frequency": "1" } }
```

- `loss_tangent` is optional and left out of files when absent.
- With it, `epsilon_r` is the real part of ε_r **at `frequency`**, not the
  value at infinite frequency: that is how the numbers are quoted.
- `tan_delta` (not negative) and `frequency` (positive, in the project's
  frequency unit) are constant fields.
- `epsilon_r` must then be constant too (`variable_not_allowed`), and the
  material may have no electric dispersion terms (`conflict`, a new issue
  code): with both, the frequency `epsilon_r` holds at is unclear.
- `sigma` still adds DC conduction on top.
- `magnetic_loss_tangent` is the same on μ: with it, `mu_r` is the real
  part at its frequency and must be constant, and the material may have
  no magnetic dispersion terms. Ferrites and absorbers are given this way.

The project stores what was written, so it stays solver-agnostic: a
frequency-domain solver evaluates the exact ε_r(f) below.

## The wideband model

σ = 2πf ε₀ ε_r tan δ is right at the given frequency only; away from it the
loss falls as 1/f, wrong for any broadband pulse. The material follows the
Djordjevic–Sarkar model instead, as CST and HFSS do: causal, with tan δ
nearly constant over a band,

  ε_r(f) = ε∞ + Δε / (m₂ − m₁) · log₁₀((f₂ + j f) / (f₁ + j f)),
  f₁ = 10^m₁, f₂ = 10^m₂.

The band is fixed at **three decades either side** of the given frequency,
so it fits a GHz board and a THz film alike. ε∞ and Δε are set so that
ε_r(f₀) has the given real part and loss tangent.

The model is a uniform spread of Debye relaxations over log f, so it is
also, very nearly, a sum of Debye terms. `loss_tangent::fit` in core takes
**two terms per decade** (12), at the decade midpoints, and sets ε∞ and
their weights so the sum matches ε_r and tan δ exactly at f₀. Over
f₀/100 … 100 f₀ it is within 10⁻⁴ of the exact model. Time-domain solvers
run these Debye terms; the 1D FDTD already does, so it needs nothing new.

Over six decades ε∞ falls to zero near tan δ = 0.22, whatever ε_r is:
above that the material cannot be wideband, and the model reports
`out_of_range` on `loss_tangent.tan_delta`.

## Model, capabilities, GUI

- Each model material with a loss tangent carries `loss_tangent_fit`, and
  with a magnetic one `magnetic_loss_tangent_fit`:
  `{ infinite, terms: [{ delta, relaxation_time }] }` in SI, `infinite`
  being ε∞ or μ∞, so a script sees what a solver runs.
- The `loss_tangent` capability covers both.
- Solvers list `loss_tangent` as a capability of its own, apart from
  `dispersion`: one may evaluate the exact model and run no Debye terms,
  or the other way round. Without it a setup gets `unsupported` on
  `loss_tangent`.
- The materials editor gets an electric and a magnetic "Loss tangent"
  toggle with the two fields each; ε_r (μ_r) reads "at f" while one is on.

## Checks

- The fit reproduces ε_r and tan δ at f₀ and stays within 10⁻⁴ of the
  exact model across f₀/100 … 100 f₀.
- An FDTD slab of a loss-tangent material reflects as the exact
  Djordjevic–Sarkar permittivity predicts.
- Model issues for a varying ε_r, dispersion terms alongside, and too
  large a tan δ.
