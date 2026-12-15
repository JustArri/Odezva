# Test solver

A solver without physics, for testing everything around solvers: the GUI,
scripts, job handling and result storage. Start the job service with
`--test-solver` (`scripts/dev.sh` does by default) and it hosts two next
to the real solvers: `test_time_domain` (probes give time signals) and
`test_frequency_domain` (spectra, no time-varying materials, expression
signals or time snapshots). A setup picks one by id.

Both take `cells_per_wavelength` (ignored) and a frequency count:
`frequency_points` (default 1001) or `points` (default 101).

It writes results of the right shapes and units:

- a Gaussian pulse at every probe, with its spectrum,
- zero fields in monitors, on 51 points across their region or the
  domain (a time monitor without an end as if the run stopped 10 steps
  after its start),
- zero S-parameters.

It offers one diagnostic, `steps` (per run): the step count, and
`fraction` against `step`.

It reports progress like a real solver (10 steps per terminal), and
`--test-solver-step-ms <ms>` slows each step down, to try cancelling or
watch progress.
