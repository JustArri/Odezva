# Z and Y matrices, and renormalizing S

An S-matrix is referred to each port's reference impedance, set on the
port before the run. Circuit work often wants other forms of the same
network: S against other impedances (50 Ω after a run made against the
line's own), or the impedance matrix Z and the admittance matrix Y, which
do not depend on any reference. All of them follow from the S-matrix and
its reference impedances, so none needs another run.

## What other tools do

- **CST**: "Renormalize S-Parameter" is post-processing on the project.
  It lists the ports with their impedances, takes a new impedance per
  port mode (or one for all) and recomputes the S-parameters in place;
  "Unnormalize" goes back. It needs the full S-matrix, or the modes that
  were not excited excluded. "Calculate Y/Z/VSWR/Pseudo Wave S Matrices"
  adds Y and Z matrices as further results of an S-parameter set.
- **HFSS**: each port has a renormalization impedance, applied in
  post-processing without solving again; Z and Y matrices are report
  quantities beside S.
- **openEMS** and **scikit-rf**: a script computes S against any
  reference from the port voltages and currents; scikit-rf's `Network`
  has `renormalize(z_new)` and the `z` and `y` properties.

## The request

A read-only request on a finished job's S-matrix result, next to its
datasets:

```
GET /api/jobs/{job}/results/{output}/network?parameters=z
GET /api/jobs/{job}/results/{output}/network?parameters=s&reference_impedances=50,75
```

| Query | Values |
|---|---|
| `parameters` | `s` (default), `z` or `y` |
| `reference_impedances` | for `s` only: Ω, comma-separated, each positive: one per terminal in the S-matrix's order, or one for all (absent: the result's own) |

It answers one array `[frequency, i, j]`, complex, like the S-matrix's
`values`: JSON by default, the `.npy` file with
`Accept: application/x-npy`. Its unit is Ω for Z, S for Y and none for
S; in 1D impedances are per square, as the reference impedances are. The
frequencies are the S-matrix's.

- `not_found`: no such job or output, or the output has no S-matrix
  result (a joint run's S-parameters are active S-parameters).
- `invalid_request`: unknown parameters, a count of impedances other than
  the terminals', an impedance that is not a positive number, or
  impedances with `z` or `y`.

## The math

With power waves and real reference impedances R = diag(Rᵢ), a port's
voltage and current are V = √R (a + b) and I = √R⁻¹ (a − b). With b = S a:

- Z = √R (I + S)(I − S)⁻¹ √R
- Y = √R⁻¹ (I − S)(I + S)⁻¹ √R⁻¹
- From R to R′: with Γᵢ = (R′ᵢ − Rᵢ)/(R′ᵢ + Rᵢ) and
  Cᵢ = (Rᵢ + R′ᵢ)/(2√(RᵢR′ᵢ)),
  S′ = C (S − Γ)(I − Γ S)⁻¹ C⁻¹.

The last is the formula that already refers each run's S-matrix from the
ports' own wave impedances to their reference impedances; it moves from
the runtime into `odezva-core` with the other two. Where a matrix to
invert is singular (Z of an ideal open, Y of an ideal short), the entries
are NaN: `null` in JSON. A computed S is never exactly singular, so a
network that has no Z or Y in theory (Y of a shunt element, Z of a series
one) gets large values dominated by the run's error instead.

The S-matrix is referred to its reference planes, so Z and Y are too: the
impedances seen at the planes.

## Where we differ

- **A request, not a result.** CST and HFSS change the project's
  S-parameters in place or add results; here the stored S-matrix stays as
  the run made it and any number of other forms are asked for, as a
  script would with scikit-rf. Nothing is stored, so nothing goes stale.
- **No Z and Y outputs.** They would be the same numbers as S, stored
  twice; a request gives them for every S-matrix, also of jobs run
  before.
- **Real reference impedances only**, as ports have them; for real
  impedances power waves and pseudo-waves agree, so there is one
  definition. Complex references come with a need for them.
- Like CST, it needs the **full S-matrix** of the ports it covers: an
  S-parameters output over a subset of ports gives Z and Y of that
  subset with the other ports terminated in their reference impedances.

## In the GUI

The S-parameters view gets a picker for S, Z and Y. For S, the reference
impedances are fields per port, filled with the result's own; changing one
asks for the renormalized matrix. Z and Y are drawn with the general
complex views (magnitude, phase, real and imaginary parts).

## Tests

- Z and Y of a series impedance and of a shunt admittance between two
  ports, from their S-matrices, against the textbook matrices; Z Y = I;
  Z of an ideal open is not finite.
- Renormalizing to other impedances and back gives S again; Z from S at R
  equals Z from the renormalized S at R′; a series impedance renormalized
  is the same impedance between the new references.
- A 200 Ω resistive sheet in the 1D FDTD with both reference planes moved
  onto it: every entry of Z is 200 Ω, to 0.05 % at 60 cells per
  wavelength.
- The stored result: Z of matched loads is diag(R), the renormalized S
  reflects (R − R′)/(R + R′), and the errors for impedances that do not
  fit and for an output without an S-matrix.

## Later

- **Touchstone export**: done, as the [touchstone request](touchstone.md)
  on the same stored S-matrix.
- Renormalizing **conversion matrices** and **active S-parameters**.
- **Complex reference impedances**, with a choice of power or
  pseudo-waves.
- Other two-port forms: ABCD, h and T matrices.
