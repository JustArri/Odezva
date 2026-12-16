# Monitor quantities

Field monitors record E, H, the power flow and the conduction current
density. This adds the **electric and magnetic energy densities** and the
**power loss density**: where a structure stores energy and where it turns
it into heat, the input of a thermal simulation and of SAR.

## What CST does

CST's field monitors offer the same three. Time monitors give
instantaneous values; frequency monitors give averages over a period,
with the primary fields as peak values. Its time monitors count only
conductive losses and the energy of lossless or conductive materials;
its frequency monitors count every dispersive material. It also offers
surface currents on PEC and lossy metal solids, from H at their
surfaces.

## Definitions

| Quantity | Over time | At a frequency (period average) |
|---|---|---|
| `electric_energy_density`, J/m³ | ½ E·D | ¼ Re(E·D\*) |
| `magnetic_energy_density`, J/m³ | ½ H·B | ¼ Re(H·B\*) |
| `power_loss_density`, W/m³ | σE² + σ_m H² | ½ Re(J·E\* + J_m·H\*) |

with J = σE + jωP and J_m = σ_m H + jωμ₀M, P and μ₀M the polarizations of
the dispersion terms. At a frequency, every loss counts: conduction,
dispersion, loss tangents. Over time only conduction counts, since a
polarization gives back part of what it takes within a period.

## How they are recorded

Solvers fill D, B, P, μ₀M and σ_m beside E, H and σ in the frames they
hand the recording; a solver that cannot leaves them 0. A frequency
monitor transforms only what its quantity needs, each at its own time
(D and P with E, B and μ₀M with H), and forms the average from the
phasors divided by the signal's spectrum. With a time-varying σ the
transform is of σE itself, as for the current density.

The results are scalar: `ScalarSnapshot` at a frequency and
`ScalarSeries` over time. A combination of runs cannot sum them, since
they are quadratic in the fields; it skips them, as it does the power
flow.

## Where we differ

- **Dispersion over time too.** D and B hold the polarization, so the
  time-domain energy densities see dispersive materials, which CST's do
  not. ½ E·D is then the field's share, not the polarization's own
  stored energy.
- **No surface current in 1D.** A 1D conductor's surface current is the H
  beside it, which an H monitor shows. It comes with 2D, where surfaces
  have extent.

## Tests

- A plane wave in vacuum holds ¼ ε₀ |E|² electric and the same magnetic
  energy density, within 1 %.
- The loss density over a slab with σ, σ_m, a Debye and a magnetic
  Lorentz term adds up to the energy balance's absorbed power, within 2 %.
- Over time the electric energy density is ½ εE² and the loss density
  σE², at each sample.
