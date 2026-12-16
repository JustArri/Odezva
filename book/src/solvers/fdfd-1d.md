# 1D FDFD

`fdfd_1d`, the frequency-domain solver. It solves Maxwell's equations at
one frequency at a time, by finite differences on the same non-uniform grid
as the [1D FDTD](fdtd-1d.md), meshed by the same mesher.

Each cell is homogeneous, so the solver gives it its exact two-node
relation rather than the usual second-order difference: a layered
structure, its dispersion included, comes out exactly at any cell size.
Cells per wavelength only set how finely field monitors and probes are
sampled, and how accurately the energy balance sums the power absorbed.

It supports what a linear, time-invariant 1D structure needs:

- electric, magnetic and open boundaries; open faces reflect nothing;
- plane waves and waveguide ports;
- constant materials with Debye, Lorentz, Drude and pole terms, electric
  and magnetic, loss tangents and dispersion tables, each evaluated exactly
  at every frequency rather than as a fit in time;
- all signals; S-parameters and spectra are referred to them as in the
  FDTD, so the two solvers' results compare directly;
- field probes, field monitors at a frequency, S-parameters and energy
  balances.

It refuses time- or space-varying, anisotropic, nonlinear and lossy-metal
materials, lumped elements, diodes, Touchstone blocks and circuits, other
excitations, periodic boundaries, field monitors at times and port signals,
and solving excitations together. The FDTD does all of these.

## Settings

| Key | Group | Takes | Default |
|---|---|---|---|
| `cells_per_wavelength` | Mesh | a number above 0 | 20 |
| `min_cell_size` | Mesh | a length above 0 | 10 µm |
| `frequency_points` | Results | a whole number from 1 to 1 000 000: frequencies of spectra and S-parameters over the project range | 1001 |

A field monitor adds its own frequency. Each frequency is one tridiagonal
solve per excitation: 1001 points on a 115-cell grid take 30 ms.

## Diagnostics

`mesh`, as in the FDTD: the cells, their sizes and the fewest cells per
wavelength. Its `dt` is the time step the FDTD would take, unused here.

## Errors

A lossless structure closed by walls on both sides has no solution at its
resonances: the job fails there, naming the frequency. Add a little loss
or an open face, or move the frequency points off the resonance.

See the [design](../design/fdfd-1d.md) for the discretization.
