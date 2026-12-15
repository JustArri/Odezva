# Results

Results are physical and solver-agnostic: what the outputs asked for, in SI
units, whichever solver made them.

```
Results { job, outputs: [OutputResult] }
OutputResult { output, name, excitation, data }

data (tagged by `type`)
├── time_signal      a probe in a time-domain run, with its spectrum
├── spectrum         a probe in a frequency-domain run
├── field_snapshot   a frequency monitor
├── field_series     a time monitor
└── s_matrix         S-parameters: ports, reference_impedances, frequencies, values
```

Probes and monitors have one result per excitation, with `excitation` set
to the excitation solved; S-parameters have one result for the whole run
(`excitation` is null).

| Type | Contents |
|---|---|
| `TimeSignal` | `start`, `step`, `values` (real, evenly sampled), and a `spectrum` |
| `Spectrum` | `frequencies`, `values` (complex) |
| `FieldSnapshot` | `frequency`, `positions`, components `x`, `y`, `z` (complex phasors) |
| `FieldSeries` | `times`, `positions`, components `x`, `y`, `z` (real, `[times, points]`) |
| `SMatrix` | `ports`, `reference_impedances` (Ω), `frequencies`, `values` (complex, `[frequency, i, j]`: S_ij with port j excited) |

- Spectra, monitor phasors and S-parameters are **divided by the
  excitation signal's spectrum**, so they describe the structure, not the
  pulse.
- Phasors follow x(t) = Re(X e^{jωt}).
- S-parameters are over the project's frequency range, sampled by the
  setup's frequency points.
- Positions are the solver's sample points in metres.

## Datasets

Every array is a **dataset** with a shape, an SI unit and a type (`real` or
`complex`). Results per excitation are prefixed with the excitation's id:
`e0.values`, `e0.frequencies`, `e0.spectrum` for a probe in the run of
excitation 0; S-parameters have plain `frequencies` and `values`. In the
index, the arrays sit inside each result's `data`, each with its `dataset`
name, `shape`, `unit` and `dtype`.

| Request | Answer |
|---|---|
| `GET /api/jobs/{id}/results` | The index: every result with its datasets' names, shapes, units and types |
| `GET /api/jobs/{id}/results/{output_id}/{dataset}` | The array as JSON |
| the same with `Accept: application/x-npy` | The array as a NumPy `.npy` file |

As JSON, an array is `{ "shape": [...], "unit": "V/m", "dtype": "real",
"values": [...] }`; complex values are `{ "re": …, "im": … }`.

## Storage

```
~/.local/share/odezva/jobs/<job id>/
├── job.json        the job with its state
├── spec.json       the job spec
├── results.json    the results index
└── data/<output id>/<dataset>.npy
```

The `.npy` files are exactly what `numpy.save` writes (format 1.0, complex
values as `complex128`), so you can also read them straight from disk.
Results stay until their job is deleted; closing or deleting a project
leaves its jobs.
