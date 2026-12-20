# Optimization

Status: proposed on 2026-12-20, and the decisions below taken as
recommended that day: the user chose approval per batch for assisted
mode, and left the rest to the recommendations. Built the same day
([usage](../project/sweeps-optimizations.md#optimizations)).

An optimization looks for parameter values that meet some goals, such as
|S11| under −10 dB over a band, by running the setup at points an
algorithm chooses, each point chosen from the results of the ones before.
Scripts and agents will often bring their own algorithms; others want one
that is built in; and some want to watch and steer: approve a batch,
change a point, stop early. All three are one loop, **ask and tell**: an
algorithm asks which points to run next, the points run, and the
algorithm is told how well they scored. The service keeps the loop's
record whoever drives it.

[Parameter sweeps](parameter-sweeps.md) already run any points: a job
spec's `values` set the parameters, and a sweep job runs many points
side by side. What is missing is goals measured from the results, a
study that records every evaluation, and algorithms.

## What others do

- **CST**: the optimizer takes parameters with bounds and an initial
  value, and goals on 1D results or result templates (`<`, `>`, `=`,
  *move min*/*move max*), each over a range and weighted; their
  violations sum to one cost. Algorithms: Trust Region Framework (with
  sensitivities), Nelder–Mead simplex, CMA-ES, genetic, particle swarm,
  interpolated quasi-Newton. Every evaluation is kept and plotted; the
  best can be written back to the parameters. Points run in parallel on
  DC servers where the algorithm allows.
- **HFSS** (Optimetrics): goals as cost functions on any report
  quantity, with weights; quasi-Newton, sequential nonlinear
  programming, genetic and screening; a table of every evaluation.
- **COMSOL**: an optimization study around any study, objectives and
  constraints as expressions; gradient-free Nelder–Mead, BOBYQA,
  COBYLA and Monte Carlo, or gradient-based SNOPT and MMA by the adjoint.
- **Tidy3D**: adjoint gradients (`tidy3d.plugins.autograd`) for inverse
  design, the loop in the user's Python; also a design plugin for
  sweeps and Bayesian search.
- **Meep, openEMS**: scripts with SciPy, NLopt or their own adjoint.
- **Ask/tell libraries** (Optuna, Nevergrad, Ax, `cma`): the algorithm
  only proposes and learns; who runs the points is up to the caller.
  This is the interface others build on.

Everyone keeps every evaluation and reduces the goals to one cost. Only
the scripting tools separate the algorithm from running the points,
which is what lets a script, a built-in algorithm and a person take
turns.

## Proposal

```
optimization {
    name, setup,
    parameters: [{ parameter, min, max, start? }],   start: the project's value
    goals:      [{ measure, operator, target, weight? }],
    algorithm:  nelder_mead | cma_es | external,
    batch?, budget?                                  points at once, at most
}

measure   s { row, column, band }            |S| in dB over a band
        | s_phase { … } | z | y { … }        other network forms
        | gain { output, theta, phi, band }  far field
        | resonance { output, band }         fitted from a time signal
        | told { name }                      a value the client tells
operator  below | above | equal | minimize | maximize
```

- **Goals** are measured on the job service from a point's results, so a
  script need not fetch arrays to score a point. Each goal's violation
  over its band (CST's sum of squares, normalized by the target) times
  its weight adds to the point's **cost**; `minimize` and `maximize`
  take the measure itself. A point that fails costs infinity: an
  invalid model is the algorithm's to learn from, not an error.
- **A study** is the record on the job service: the snapshot, every
  evaluated point with its values, goal values, cost and job, and the
  best so far. It is a group job, as a sweep is, so its points run on
  the services' workers and it outlives the client.
- **Ask and tell**:
  - `POST /api/jobs/study` starts a study from an optimization's spec;
  - the algorithm's next batch, not yet run, is `proposal` in the
    record, and `POST /api/jobs/{id}/approve` runs it (as built, in
    place of an `ask` route);
  - `POST /api/jobs/{id}/evaluate` runs points, the asked ones or
    any others, and records them with their goals and cost as they
    finish (events per point);
  - `POST /api/jobs/{id}/tell` adds `told` goal values, or a whole
    cost, to a point, for goals only the client can measure;
  - `POST /api/jobs/{id}/close` takes no more points;
  - `GET /api/jobs/{id}/study` gives the record.
- **Three ways to drive it**, all on that loop:
  - **built in**: the job service asks, evaluates and tells by itself
    until the budget or a tolerance;
  - **external**: the algorithm is the client's, which evaluates the
    points it chooses and reads their costs; the service only runs and
    records;
  - **assisted**: the built-in algorithm asks, and each batch waits for
    approval; a person in the GUI or an agent over MCP may change,
    drop or add points before it runs, and the algorithm is told what
    actually ran. Nelder–Mead and CMA-ES both accept points they did
    not propose (CMA-ES directly; the simplex by restarting around the
    best).
- **The result** is the record; applying the best point to the project's
  parameters is a separate, explicit edit in the editor, so a project
  changes only when asked.
- **Batches**: CMA-ES proposes a whole population, which runs side by
  side; Nelder–Mead is sequential, one or a few points at a time, so it
  suits a single fast service.

## Decisions

1. **Where an optimization lives.** Taken: a project entity
   beside sweeps (`optimizations`), naming a setup, saved and run like a
   sweep, its studies kept on the job service as jobs. Alternative: a
   study request only, saved nowhere in the project.
2. **Goals.** Taken: measured on the job service from the
   built-in measures above, plus `told` values for anything else.
   Alternative: the client always scores the points itself, and the
   service only runs them.
3. **First algorithms.** Taken: Nelder–Mead (few parameters,
   sequential) and CMA-ES (more parameters, batches, noisy costs),
   written here without new packages. Later: a trust region or a
   surrogate (Gaussian-process) model for expensive 3D runs, and adjoint
   gradients, which need solver support.
4. **Assisted mode.** Taken (the user's choice): approval per batch, with points that
   can be changed before they run, as above. Alternative: the built-in
   algorithm runs alone, and a client can only pause, stop, or evaluate
   extra points.
5. **Bounds only.** Taken: box bounds on the parameters, and
   constraints as goals (an `above` goal with a high weight). Hard
   constraints later.

## Clients

- **GUI**: an Optimizations section (parameters with bounds, goals,
  algorithm, budget), Run; a study view with cost per evaluation, the
  best point, each goal's measure against its target, and in assisted
  mode the next batch to approve or edit; and "Apply best" to the
  project.
- **MCP**: optimizations edited as other entities; `run_optimization`,
  and `approve`, `evaluate`, `tell` and `study` for an agent that
  drives the loop or approves batches.

## Phases

1. Goal measures on a job's results, and the cost; a test against
   costs computed by hand.
2. The study on the job service: `evaluate`, `tell`, the record and
   its events, external driving only.
3. The optimization entity in the editor and the project file; Nelder–
   Mead and CMA-ES, driven built in and assisted.
4. Clients: GUI and MCP.

## Notes from the user

- **Dual-band impedance.** CST could not hold an antenna's input
  impedance to one value at one frequency and another at the next.
  Here each goal has its own band, which may be a single frequency, so
  that is two goals on Z11 (or on |S11| referred to each impedance).
  A network goal can measure the distance from a complex target,
  |Z11 − (25 + j10) Ω|, or S referred to impedances of its own.
- **Custom cost functions** stay with the client: in external or
  assisted driving a script tells a point's whole cost, computed however
  it likes. No cost expressions are built in.

## As built

- **Phase 1** (2026-12-20): goals and their cost in
  `odezva_core::jobs::goals`; `POST /api/jobs/{id}/goals` (and its MCP
  tool) measures them on any finished job, a sweep's by point.
  Measures: a network entry (S, Z or Y; dB, magnitude, phase, real,
  imaginary, or the distance from a complex value; S optionally
  referred to other impedances), a far-field pattern in one direction
  (directivity, gain or realized gain, dBi, interpolated between the
  pattern's angles), the strongest resonance's frequency or Q, and told
  values. A band takes the stored frequencies inside it and the values
  interpolated at its ends.
- **Phase 2** (2026-12-20): the study on the job service, driven from
  outside. `POST /api/jobs/study` takes the setup's spec, the goals
  (none: the client tells every cost), a budget and the services; the
  study is a job whose `parts` grow as `evaluate` runs points on the
  services' workers in turn. Each point is a job with its `values`,
  checked before any runs. When its job finishes it is scored: by the
  goals, measured on the service that ran it; or it waits for the
  client to `tell` its `told` values, or with no goals its cost. A
  told cost stands for the goals'. A point whose job fails stays
  without a cost, and an algorithm takes it as infinite. The study
  finishes once it is closed or its budget is spent and every point
  has run; cancelling it cancels its running points. `tell` still
  works on an ended study's record. Each change to a point is a
  `study_evaluation` event, with the best point. A study is not rerun.
  The record is `study.json` beside the job.
- **Phase 3** (2026-12-20): the `optimizations` entity beside sweeps:
  a setup, the varied parameters with `min`, `max` and an optional
  `start` (the middle by default), goals with frequencies in the
  project's unit, the algorithm, the drive (`auto`, `assisted`,
  `external`), a batch, a budget (100) and a tolerance (0.001 of the
  bounds). It follows renamed parameters, and a parameter or setup it
  names cannot be deleted. The editor's `study-spec` gives the job
  spec, the goals in Hz and the search; `POST /api/jobs/study` takes
  it. The algorithms, in `odezva_core::jobs::optimize`, work in the
  unit box of the bounds:
  - **Nelder–Mead** runs its start and a step of 0.15 of the box along
    each axis as its first batch, then one or two points at a time. It
    moves freely in its own coordinates, which are folded into the box
    (see pitfalls), and has converged when every vertex is within the
    tolerance of the best.
  - **CMA-ES** samples a population (by default 4 + 3 ln n, at least
    two; `batch` sets it) around its start with a step of 0.3, clamped
    into the box, and has converged when its step has shrunk below the
    tolerance. Points it did not propose are taken in with their step
    limited.

  The thread that follows the study asks the algorithm for a batch,
  runs it (`auto`) or keeps it as the record's `proposal` until
  `approve` (`assisted`), and tells the algorithm the batch's costs
  once every point is scored; a failed point costs infinity. Approved
  points may be changed: one in place of a proposed point stands for
  it, proposed points left out count as failed, extra points run as the
  client's. Points the client evaluates on its own are told the
  algorithm too. The study closes when the algorithm has converged
  (`converged` in the record) or the next batch does not fit the
  budget. `run_optimization` on MCP runs an optimization as
  `run_sweep` runs a sweep.
- **Phase 4** (2026-12-20): the GUI. An Optimizations section edits
  the parameters' bounds and start, the goals (network entry with its
  form, far-field direction, the strongest resonance, or a told value;
  band, operator, target, weight), the drive, the algorithm with
  CMA-ES's population, the tolerance and the budget, and starts the
  study on a job service, or spreads its points over several. The Jobs
  section shows a study's record beside its job: the best cost so far
  per point, the best point with each goal's measured range, miss and
  share of the cost, every point, and in assisted search the proposed
  batch, whose values may be changed before it runs, or rejected.
  "Apply to the project" sets the parameters to the best point's
  values, as an edit that undo takes back; closing a study drops the
  batch it proposes. MCP's tools for `approve`, `evaluate`, `tell`,
  `close` and `study` come from the job service's API.
- **After phase 4** (2026-12-20): network goals take `load_impedances`,
  complex, and measure S as power waves referred to them (Kurokawa's
  `F (Z − R*)(Z + R)⁻¹ F⁻¹`), so a goal can hold a tag antenna to an
  RFID chip's conjugate in each band; the part `accepted` gives
  1 − |x|², the power transmission coefficient. The GUI's goal editor
  sets one complex impedance for all terminals. A job service that
  restarts settles a study's record: points that had not run fail, and
  a proposed batch is dropped; a study is not resumed. The study view
  plots every point's cost against a parameter. The worked example,
  a T-match tag for 866 and 915 MHz, is in
  [Sweeps and optimizations](../project/sweeps-optimizations.md).
- **Verifying** (2026-12-20): an optimization may verify its best points
  on a setup it trusts and correct the others' goals by the difference,
  and a study whose goals are all targets stops once one is met; see
  [Verified optimization](verified-optimization.md).

