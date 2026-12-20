# Touchstone export

Circuit simulators, VNAs' software and scripts read network data as
Touchstone files: `.sNp` (and `.yNp`, `.zNp`) for version 1, `.ts` for
version 2.0. Exporting an S-matrix as Touchstone lets a result go into
ADS, AWR, Qucs, SPICE tools or scikit-rf directly.

## The format

- An option line, `# GHz S MA R 50`: the frequency unit (Hz, kHz, MHz,
  GHz), the parameters (S, Y, Z), the number format (MA: magnitude and
  angle in degrees; DB: 20 log₁₀ of the magnitude and the angle; RI: real
  and imaginary parts) and one reference impedance.
- Then per frequency the matrix, each entry as two numbers: a two-port as
  `f S11 S21 S12 S22` on one line; otherwise row by row, each row on a
  new line, at most four entries per line.
- Comments start with `!`.
- **Version 1** has one reference impedance for every port, and stores
  Z and Y divided and multiplied by it (z = Z/R, y = Y·R).
- **Version 2.0** adds keywords: `[Version] 2.0`, `[Number of Ports]`,
  `[Two-Port Data Order]` (required for two ports), `[Number of
  Frequencies]`, `[Reference]` with an impedance per port, `[Matrix
  Format] Full`, `[Network Data]` and `[End]`. Its Z and Y are in Ω and
  S, not normalized.

## What other tools do

- **CST** exports S, Y or Z, version 1.0 or 2.0 (or MDIF), in MA, RI or
  DB, over the full band or a narrower, down-sampled one. Version 1
  renormalizes S to one impedance; 2.0 takes one per port mode, or
  "Automatic": the data as it is, renormalized only where impedances are
  complex or vary with frequency. It names the port modes in the header
  comments.
- **HFSS** exports `.sNp` with a renormalization impedance per port, a
  choice of format and frequency unit, and Touchstone 2.0 as an option.
- **openEMS** and **Meep** leave it to scripts; **scikit-rf**'s
  `Network.write_touchstone(form=…)` writes version 1 files with the
  ports' impedances as comments.

## The request

A read-only request on a finished job's S-matrix result, like the
[network request](network-parameters.md):

```
GET /api/jobs/{job}/results/{output}/touchstone
GET /api/jobs/{job}/results/{output}/touchstone?parameters=z&format=ri&frequency_unit=MHz
GET /api/jobs/{job}/results/{output}/touchstone?reference_impedances=50
```

| Query | Values |
|---|---|
| `parameters` | `s` (default), `z` or `y` |
| `format` | `ma` (default), `db` or `ri` |
| `version` | `1` or `2`; absent: 1 where one reference impedance serves every port, else 2 |
| `reference_impedances` | Ω, comma-separated: one per terminal, or one for all. For S, the impedances S is renormalized to (absent: the result's own); for Z and Y in version 1, the one impedance they are normalized by (absent: 50 Ω) |
| `frequency_unit` | `Hz`, `kHz`, `MHz` or `GHz`; absent: the project's, GHz for a project in THz |

The answer is the file, `text/plain`, with a `Content-Disposition`
naming it after the output: `S.s2p`, `S.z2p`, or `S.ts` for version 2.0.

- Without a version, S is written as version 1 when every port's
  reference impedance is the same, and as version 2.0 with `[Reference]`
  otherwise: the data as it is, CST's "Automatic". Z and Y without a
  version are version 2.0, in Ω and S as they are.
- `version=1` with S against different impedances, or `version=2` with
  impedances for Z or Y (they need none), is `invalid_request`, as is
  `THz`, which neither version has.
- The header comments name the program, the job, the project and the
  output, each port mode in matrix order with its excitation's name, and
  the reference planes where they were moved.
- Numbers are written with ten significant digits. An entry that is NaN
  (Z of an ideal open) is written as `NaN`, which readers such as
  scikit-rf accept and strict ones refuse.

## Where we differ

- **No frequency range or down-sampling.** The frequencies are the
  S-matrix's, set by the setup's frequency points; CST's narrower export
  exists because its sampling is fixed by the solver. A narrower range is
  a setup change here.
- **MDIF for sweeps** (2026-12-20): CST exports a parameter sweep's
  S-parameters as one MDIF file, and so does a sweep job here: a block
  per finished point after its `VAR` lines (each parameter's value in
  project units), each block version 1 data with the AWR-style column
  names (`n11x n11y …`, one `%` line per matrix row, a two-port's on one
  line in Touchstone's 21-before-12 order), which ADS, AWR and scikit-rf
  read. Its own tests check the layout, and a sweep's export against its
  points' Touchstone files.
- **Version chosen from the data** when not given, so a file never
  carries a reference impedance that differs from what S is referred to.
  CST's version 1 "Off" option writes R 0 when ports differ, which no
  reader can use.
- **Same request family as Z, Y and renormalization**: one place on the
  job service turns a stored S-matrix into other forms, for the GUI and
  for scripts.

## In the GUI

The S-parameters view gets a Touchstone button next to the S/Z/Y picker,
with the number format beside it. It writes what the view shows: S
against the impedances in the fields, or Z or Y.

## Tests

- A two-port in version 1: option line, the 11 21 12 22 order on one
  line, MA, DB and RI numbers read back to the matrix.
- A three-port and a five-port: rows on lines of their own, wrapped at
  four entries.
- Version 2.0 with per-port references: the keywords, the `[Reference]`
  line and `[End]`; Z in Ω unnormalized; version 1 Z normalized by R.
- The request: defaults, the file name, renormalized S, and the errors.

## Later

- Touchstone 2.1's `[Begin Information]` block for the port names, once
  readers commonly take it.
- Importing Touchstone files as elements (see the roadmap's Touchstone
  blocks).
