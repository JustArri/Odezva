# Parameter sweeps

Status: proposed on 2026-12-20, and the four decisions below taken as
recommended by the user that day. Built the same day
([usage](../project/sweeps-optimizations.md#sweeps)).

A script can already sweep: set a parameter, update the model, run, read
the results, repeat. A built-in sweep adds what a script has to rebuild
each time: the points saved with the project, run side by side on every
job service, results kept together and labeled by their parameter
values, curves overlaid in the GUI, and exports across the points
(Touchstone per point, MDIF later). It is also the fourth way to split
a job, after runs and bands: by point.

## What others do

- **CST**: a parameter sweep is a list of *sequences*, each a parameter
  over a linear range (count or step), a logarithmic one or a list; the
  sequences' points are all combined. It is saved with the project and
  run from the Par. Sweep dialog, locally or on DC servers, point by
  point. Result templates are evaluated after every run, and the 1D
  results of each point are kept under its parameter values; a
  parametric plot varies one parameter with the others held.
- **HFSS** (Optimetrics): a parametric setup holds variables, each over
  a linear step, linear count, decade or octave count, or a list; their
  points are all combined, or *synced* so that several step together.
  Results report against any swept variable. Geometry changes remesh.
- **COMSOL**: a study's parametric sweep takes parameters with value
  lists, as *all combinations* or *specified combinations* (zipped),
  and warns that all combinations grow fast.
- **Sonnet**: linear sweeps over every combination of its variables'
  values; parameter sweeps over a table.
- **Meep, openEMS, Tidy3D**: scripts, a loop or a `Batch` of
  simulations, results combined by the user.

Everyone offers ranges and lists; CST and Sonnet combine all, HFSS and
COMSOL also zip. All keep each point's results, labeled by its values.

## Proposal

```
sweep { name, setup, parameters: [{ parameter, values }], combine? }

values   { list: [expression] }
       | { from, to, count }          linear, both ends included
       | { from, to, step }
combine  all (default) | together     together: the lists step in step
```

- **A point is a job.** Each point's job spec is the project snapshot
  with the swept parameters' expressions replaced by the point's values;
  the job service builds the model from it as ever. A point whose model
  has issues (a box of negative size) fails alone, with its issues; the
  others run.
- **Each point meshes on its own**, since a parameter may move geometry.
- **A sweep job** on one job service follows its points, as a split job
  follows its parts, on that service's workers or across services. It
  reuses the group job: its state, cancel and delete, remote points.
  A point may itself be split by runs or band.
- **Results** stay each point's own, and the sweep job lists the points
  with their parameter values (in the project's units) and jobs.
  Small results are also joined along a new first axis, the point: an
  S-matrix `[point, frequency, row, column]`, a spectrum `[point,
  frequency, …]`, a scalar output `[point]`. Large ones (field monitors,
  far fields) stay on their points.

## Decisions

1. **Where a sweep lives.** a project entity of its own,
   beside setups (`sweeps`), naming a setup, saved with the project and
   run like a setup; so one setup serves several sweeps and the GUI
   lists them. Alternatives: a `sweep` field on the setup, or a run
   request only (`POST /api/jobs/sweep`), saved nowhere.
2. **Values.** lists and linear ranges (count or step);
   logarithmic ranges later.
3. **Combining.** all combinations by default, and
   `together` for lists of one length that step in step (HFSS's sync,
   COMSOL's specified combinations). A combined sweep's size is shown
   before it runs.
4. **Joined results.** as above, the small ones joined
   along a point axis and the large ones left on their points.
   Alternative: only the list of points and jobs, clients reading each.

## Clients

- **GUI**: a sweep form (parameters, values, combining, size), Run as a
  setup's, and result charts that overlay the points, one curve each,
  labeled by their values, with a choice of the parameter to vary when
  several are swept (CST's parametric plot).
- **MCP**: sweeps edited as other entities, `run_sweep` with `split` as
  `run_setup` has, and results read by point.
- **Touchstone**: one file per point; MDIF (several points in one file)
  later ([touchstone](touchstone.md)).

## Phases

1. Parameter overrides in a job spec, applied before the model is built;
   a test that an override equals editing the parameter.
2. The sweep entity, its values and combining, in the editor and the
   project file.
3. The sweep job on the runtime, points on its workers and other
   services, and the joined results.
4. Clients: GUI form and overlaid charts, MCP, Touchstone per point.

## As built

Done on 2026-12-20, all four phases. Where it differs from the proposal:

- **Results are tagged, not stacked.** A sweep job's results list holds
  each finished point's outputs and diagnostics, each with `point`, its
  index; `points` lists every point's values. Nothing is joined along a
  point axis: a point's frequencies can differ from another's (a swept
  band, a swept cell size), and each output keeps its own shape and
  type, so clients read a result as they read any other. Small arrays
  are copied to the sweep job as `p<point>.<dataset>`; large ones stay on
  the point's job, found through the location's `dataset`.
- **Refused or failing alone.** Values the parameters cannot take (an
  unknown or repeated parameter, an expression that does not evaluate)
  refuse the whole sweep before any point runs. A point whose model is
  invalid, or whose run fails, fails alone and is named in the
  warnings; the sweep job fails only if no point finished.
- **Exports by point.** Touchstone, network parameters and VTK take
  `point`: a Touchstone file is named `<output>_p<point>` and says the
  point's values in a comment. MDIF holds every point in one file
  (2026-12-20, [Touchstone design](touchstone.md)).
- **A point may be split** (2026-12-20) by runs or band: `split` in the
  sweep request (`{"by": "band", "parts": 2}`), `run_sweep`'s
  `split_points`, the GUI's **Points: split by …**. Each point is then a
  split job on the sweep's own service, whose parts go to the services'
  workers; the sweep follows the points as before and joins their
  joined results. Arrays a point's join left with its parts stay
  there, the sweep's results pointing at them. A point whose model
  cannot be built runs whole, to fail alone. Rerunning the sweep splits
  its points again as the first one was.
- **Overrides in a job spec.** `values` in any job spec sets parameters
  by name before the model is built, so a script can run one point of
  its own without a sweep.
- **GUI**: a Sweeps section (parameters, values as count, step or list,
  combining, point count, Run or spread over services); results pick
  the point, and S-matrices and spectra overlay every point's |·| in
  dB, one curve each, labeled by their values. Choosing which parameter
  varies along the curves (CST's parametric plot) waits.
- **MCP**: sweeps are edited by the generated tools, run by `run_sweep`
  (`spread` as `run_setup` has), and read by point.
