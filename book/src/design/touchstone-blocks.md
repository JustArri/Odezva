# Touchstone blocks

A component measured or simulated elsewhere comes as a Touchstone file:
its S, Y or Z at frequencies. A Touchstone block takes the data as an
element and fits it to an admittance a time-domain solver can step.

## What CST does

CST Design Studio's *TOUCHSTONE block* imports an `.sNp` file as an N-port
in a schematic. In a transient simulation each block must be marked
passive or active: a passive one has its S-parameters passivated. *Higher
order interpolation* fits the data with a rational function to a
*Desired accuracy*, falling back to linear interpolation when that is not
reached; linear is recommended for noisy measured data. IdEM Builder, in
the same suite, does the same fit as its own task: rational fitting,
passivity checks and enforcement, export to SPICE. 3D field solvers in
CST take a Touchstone file only through such a circuit, not as a lumped
element in the mesh.

Keysight ADS and Ansys circuit tools do the same, by convolution with the
impulse response or by a rational macromodel; vector fitting with
passivity enforcement is the standard method.

## What we do

The block is a lumped element in the field model itself: in 1D a sheet,
like an RLC element, with the one-port's admittance per square,
J = Y(ω) E. Differences from CST:

- **Always a rational fit, always passive.** There is no linear
  interpolation in time: the fit is the block. Its passivity is enforced,
  Re Y ≥ 0 at every frequency and C ≥ 0, so a run never grows from it.
  Active devices are not blocks.
- **The fit's order is searched, as for [dispersion
  tables](dispersion-tables.md)**: the lowest order, from 0 up, whose
  RMS error in S is within `error_limit` (0.01), up to `max_order` (10, at
  most 40); past that, the best fit found. The model lists it with the
  element as `block_fit`.
- **The project holds the data**, not a path to the file, since projects
  are sent as snapshots. The GUI parses the file; agents write the data
  directly.
- **One port for now.** In 1D a sheet has one port. Two-port blocks wait
  for ports on element terminals ([circuits](roadmap.md)) and for 2D.

```json
{ "name": "load", "position": { "z": "50" },
  "circuit": { "type": "touchstone", "parameter": "s", "reference_impedance": 50,
    "frequencies": [1e9, 2e9, 3e9],
    "values": [{ "re": 0.2, "im": -0.1 }, { "re": 0.15, "im": -0.3 }, { "re": 0.1, "im": -0.45 }],
    "max_order": 10, "error_limit": 0.01, "source": "load.s1p" } }
```

- `parameter` is `s`, `y` or `z`; `values` are complex, one per frequency,
  in SI: S referred to `reference_impedance` (Ω, 50 by default), Y in S,
  Z in Ω. `frequencies` in Hz, increasing.
- A short circuit (S = −1, Z = 0) has no admittance and is refused.
- Edits check the data's shape (400); a fit that fails is `out_of_range`
  in the model.
- Solvers declare `touchstone_blocks`.

## Fitting

Y(s) = G + sC + Σ rₖ/(s − pₖ), by the `vector_fitting` module, which now
fits d + s e beside the poles and allows order 0 (a G–C sheet). Each
sample weighs by |dS/dY|², 4Z₀²/|1 + Z₀Y|⁴, so the least-squares error is
the error in S to first order. A fit with C < 0 is fitted again without C.

## Solving

The 1D FDTD steps the block like its other sheets, J̄ = αE⁺ + β, the node
solving for E⁺ exactly:

J̄ = G (E⁺ + E)/2 + C (E⁺ − E)/Δt + Σ wₖ Re (iₖ⁺ + iₖ)/2,
iₖ⁺ = aₖ iₖ + bₖ (E⁺ + E), aₖ = (1 + pₖΔt/2)/(1 − pₖΔt/2),
bₖ = rₖ (Δt/2)/(1 − pₖΔt/2),

wₖ 2 for a pair, 1 for a real pole: the update of a dispersion table's
poles. The energy balance has no circuit to split what the block took into
heat and storage, so it counts what C does not hold as absorbed; the books
close once the block has let go. Spectral losses come from E and J and
are exact.

## Checks

- A series R–L–C given as S is one pole pair at 1/√(LC); a G–C shunt
  given as Z needs no pole; a short is refused.
- Between two ports in the 1D FDTD, blocks from a lossy capacitor (as S),
  a series resonator (as Z) and a parallel tank (as Y) match the analytic
  S-parameters of the circuits within 1 %, at order 2 or less; their books
  close within 0.5 %.
- The GUI parses version 1 and 2.0 one-port files in MA, DB and RI, any
  frequency unit, normalized Z and Y of version 1 included.
