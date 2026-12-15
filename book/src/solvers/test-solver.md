# Test solver

A solver without physics, for testing everything around solvers: the GUI,
scripts, job handling and result storage. Start the job service with
`--test-solver` (`scripts/dev.sh` does by default) and it hosts two next
to the real solvers: `test_time_domain` (probes give time signals) and
`test_frequency_domain` (spectra, no time-varying materials, expression
signals or time snapshots). A setup picks one by id.

Both take `cells_per_wavelength` (ignored) and a frequency count:
`frequency_points` (default 1001) or `points` (default 101).

Its field is each excitation's signal travelling along +z at c from the
domain's start, 1 V/m at the signal's peak, unchanged by materials and
boundaries. It records it through the same recording as real solvers:

- probes give the delayed signal and its spectrum e^{−jkz} (the time-domain
  kind takes at least 200 steps of 1/(20 f_max), and runs past the last
  time monitor's end), or that spectrum alone;
- monitors have 51 points across their region or the domain;
- ports receive nothing, so S-parameters are zero and an energy balance
  keeps the incident power as its residual.

Both kinds giving the same probe spectra and frequency monitors checks the
recording's time-domain and frequency-domain paths against each other.

It offers one diagnostic, `steps` (per run): the step count, and
`fraction` against `step`.

It reports progress like a real solver (10 steps per terminal), and
`--test-solver-step-ms <ms>` slows each step down, to try cancelling or
watch progress.
