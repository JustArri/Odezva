# Far fields

A far-field output transforms the tangential fields on a closed surface
around the structure to the field far away, at one frequency, and keeps
the pattern over a grid of directions. The transform is shared by every
solver (`odezva-solver/src/recording/far.rs`); a solver only lays out
the surface and samples it.

## What is stored

Per far-field output and run, a pattern on a θ–φ grid:

- `e_theta` and `e_phi`, complex: r E without its e^{−jkr} in 3D (V),
  √ρ E in 2D (V/√m), per unit of the run's reference signal, as every
  phasor is.
- `directivity`, and where the run is driven by ports or sources `gain`,
  by ports `realized_gain`, by a lone plane wave `rcs`.
- The powers they are referred to: `radiated_power` (what the pattern
  carries), `accepted_power` and `stimulated_power`.

The grid's step is a setting (5° without one), rounded so that it
divides the circle. No surface currents are stored: another grid or
another frequency is another run. That keeps results small and ready for
scripts; CST stores box currents and transforms on demand, which suits
interactive post-processing more than agents.

## The surface

By default the surface lies one cell inside every open face, where the
energy balance measures its flux: outside the plane waves' total-field
box and the ports' launch planes, two cells in. A region moves it onto
the nearest mesh nodes of its faces, inside that automatic surface; it
must enclose every source and scatterer.

Each face samples, at each node of its tangent grid, the tangential E on
the node plane and the mean of the tangential H in the cells on either
side, as the balance does, each term weighing its share of the face.
Inside the total-field box the incident wave is taken off, so the
transform always sees the scattered field: for a plane wave the pattern
is the scattered one, and without one it is the whole field. A port's
stretch of a face is left out: what crosses it is guided, not radiated.

A running DFT at the output's frequency accumulates every term at its own
time (E's and H's half a step apart), and the signal's at E's time; the
ratio is the phasor per unit signal, as frequency monitors do.

## The transform

On the surface of outward normal n̂ the equivalent currents are
J = n̂ × H and M = −n̂ × E. Their radiation vectors

N = Σ J e^{jk r̂·r'} dS, L = Σ M e^{jk r̂·r'} dS

give, with x(t) = Re(X e^{jωt}),

- in 3D: r E_θ = −jk/(4π) (L_φ + η N_θ), r E_φ = jk/(4π) (L_θ − η N_φ);
- in 2D, invariant along y: the line sources' Green's function
  −j/4 H₀⁽²⁾(kρ) ≈ −j/4 √(2/(πkρ)) e^{−j(kρ − π/4)} puts
  −√(k/(8π)) e^{jπ/4} in place of −jk/(4π), and the result is √ρ E.

k and η are the background's, which must be constant and linear. In 2D
the angle θ runs around the x–z plane from z towards x, with
θ̂ = (cos θ, 0, −sin θ) and φ̂ = ŷ.

The sum runs over every term for every direction: 6 faces × n² cells ×
4 terms against 37 × 72 directions at 5°, spread over the machine's
threads. A 100³ grid takes a few seconds.

## Walls

A face of the surface that lies on an electric or magnetic wall is left
out, and the wall replaced by the images of the currents: across an
electric wall J's tangential part and M's normal part change sign,
across a magnetic wall the other way round. Directions into a wall see
no field. Walls on both ends of one axis would need endless images, so
the output refuses them, as it refuses periodic faces (an array's far
field needs the Floquet sum, later).

## Powers, gain and cross section

U = |E|²/(2η) is the radiation intensity (per unit length in 2D). The
pattern's power is ∫U dΩ by the trapezoid rule in θ, or around the
circle in 2D. Directions along a wall's plane count half: the field ends
there, as at the ends of a trapezoid.

- Directivity 4πU/P_rad (2πU/P_rad in 2D).
- Gain 4πU/P_acc, P_acc what the drives deliver: a port's incident power
  less what its own mode takes back, a source's ½ Re(V I\*).
- Realized gain 4πU/P_stim, P_stim what the ports bring in.

The drives' powers are known at the plan's frequencies (the frequencies
of interest) and taken linearly between them; outside them the result
has no gain. A run driven by one plane wave gives instead the bistatic
radar cross section σ = 4π|r E|²/|E_i|² (m²), in 2D the scattering
width 2π|√ρ E|²/|E_i|² (m).

## Checks

- The transform alone: a short dipole's directivity 1.5, its field
  jkηI dl sin θ/(4π) and power ηk²(I dl)²/(12π); above an electric wall
  the field doubles and below it is 0.
- 3D: a perfectly conducting sphere's backscatter matches the Mie series
  to 10⁻⁴ at ka = 0.88; a center-fed dipole a fifth of a wavelength long
  has directivity 1.52, gain within 3 % of it and realized gain
  1 − |S₁₁|² of its gain; a monopole on a ground plane twice the dipole's
  directivity. The GPU agrees with the CPU to 10⁻³.
- 2D: a perfectly conducting cylinder's scattering width matches the
  Bessel series within 2 % of its peak with E along the axis and 0.5 %
  with H along it, converging with the mesh; a line current radiates
  alike every way (directivity 1 to 10⁻³), its gain within 10⁻³ of it
  and its power ηkI²/8.

## Later

Far fields of runs combined after the fact (the pattern is linear in the
fields, its gain is not), arrays by pattern multiplication
([arrays](arrays.md)), axial ratio and polarization bases (Ludwig 3,
circular), side-lobe levels, and the far field of periodic structures.
