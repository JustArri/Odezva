# Sweeps and optimizations

Both run a setup many times with some parameters given other values.
A sweep runs the values you list. An optimization runs values an
algorithm chooses, to bring goals as close as it can to their targets.
Neither changes the project: each point's job takes a snapshot with
its own values.

## Sweeps

A sweep names a setup and, per parameter, its values:

- a `list` of expressions;
- `from`, `to` and a `count`, both ends included, evenly spaced or, with
  `"spacing": "log"`, in equal ratios (1, 10, 100, 1000);
- `from`, `to` and a `step`.

`combine` is `all` (every combination, the first parameter changing
slowest) or `together` (the n-th values together). The sweep job runs
each point as a job of its own, on the workers of one job service or
spread over several, and tags each result with its `point`, an index
into the results' `points`.

A point may also be split as a job is, by runs or by band, with
`"split": {"by": "band"}` in the sweep request (**Points: split by
band** in the GUI): each point is then a split job whose parts share
the workers. That helps when the points are few and the workers many,
or when each point needs a band split of its own, such as a
Bloch-periodic cell.

In the GUI, a sweep job's S-parameters and spectra are drawn for every
point at once. Below them, **Against a parameter** plots each point's
value at one frequency over a parameter's values, with one line per
combination of the other parameters.

## Optimizations

An optimization names a setup, the parameters it varies between a
`min` and a `max` (from a `start`, by default their middle), and
goals. A goal holds a measure against a target:

- **network:** an entry of S, Z or Y, as dB, magnitude, phase, real or
  imaginary part, `accepted` power (1 − |x|²), or the distance from a
  complex value. S may be referred to other real impedances
  (`reference_impedances`), or as power waves to complex ones
  (`load_impedances`), such as a chip's. Without either, S is referred
  to each port's [load](excitations.md#a-ports-load) at each frequency,
  for ports with one;
- **far field:** directivity, gain or realized gain in one direction,
  in dBi;
- **resonance:** the strongest resonance's frequency or Q;
- **told:** a value a script measures and tells.

Each goal has a band in the project's frequency unit (a single
frequency when its start and end are the same), an operator (`below`,
`above`, `equal`, `minimize`, `maximize`), a target and a weight. The
target and the band's ends are numbers or expressions of the project's
parameters, such as `"target": "-10 - margin"` or `"start": "f0 * 0.98"`.
An expression is evaluated at each point with that point's values, so a
band can follow a parameter the optimization varies. A run whose goal
expressions do not evaluate with the project's own values is refused
(`400`). In the GUI the fields take either. Charts mark only goals whose
target and band are numbers, since an expression has no one value. A
point's cost adds up each goal's weight times its squared RMS miss
over the band. `minimize` adds the weighted largest value and
`maximize` subtracts the smallest.

The `drive` sets who chooses the points:

- `auto`: the algorithm runs batch after batch by itself.
- `assisted`: each batch waits on the study for approval, and its
  values may be changed, or the batch rejected.
- `external`: a script chooses the points (`evaluate`) and may tell a
  point's whole cost (`tell`), computed however it likes.

The `algorithm` is Nelder–Mead (the default, a point or two at a time),
CMA-ES (a population at a time, which runs side by side), or `genetic`,
for [masks](#masks). An
optimization is the definition; each run of it is an **optimization
run**, a job that keeps the record of its points. The job service's API
and MCP call a run a **study** (`POST /api/jobs/study`, its `study`
record). A study stops at its `budget` of
points, when its search has shrunk below the `tolerance` (a fraction
of the bounds), when closed, or when a point meets every goal: with
goals that all hold a target (`below`, `above`, `equal`), a cost of 0
cannot be bettered, so it takes no more points (`met` in the record). A
budget below the search's first batch (Nelder–Mead's simplex, one point
more than its parameters, or CMA-ES's population) is refused (`400`),
and the GUI warns beside it; a later batch that no longer fits ends the
search. The study's
record keeps every point with its values, goal values and cost, and
the best. In the GUI the Jobs section shows it: each point's cost with
the best so far (and its verified cost, when it verifies), the cost
against a parameter, the best point's goals, and **Apply to the
project**, which sets the parameters to the best point as an edit that
undo takes back. While it runs, **Stop and apply point n** cancels it
and applies its best point (before any is verified, the lowest cost):
for a cost that is good enough.

The record's `stopped` says why it took no more points: `budget`,
`batch` (the next batch needed more points than were left), `converged`,
`met`, `closed`, `failed` (the search's points could not run) or
`interrupted`; the GUI shows it as **Stopped**. **Rerun** (`POST
/api/jobs/{id}/rerun`) starts a run again from the start on its own
snapshot: the same goals, budget, search and seed, verify setup, fixed
mesh and job services. **Run again with the current project** runs the
optimization as the project defines it now. Mesh passes rerun the same
way, with their settings.

### Masks

A sweep lists a [mask](parameters.md#masks) as it does a parameter,
each value a whole mask: `{ "parameter": "pixels", "values": { "list":
["1010…", "0110…"] } }`. A job's `values` set masks the same way.

An optimization varies masks in `masks`, beside or instead of its
`parameters`: `"masks": [{ "mask": "pixels" }]`. Each free cell is one
more thing to vary, from the mask's value in the project. The
`genetic` algorithm suits them: a population of masks (`batch`, by
default twice CMA-ES's), parents picked by tournament, two-point
crossover so that runs of neighboring cells stay together, mutation
that changes about one cell in each mask (and moves numbers by a
Gaussian step), and the best of parents and children kept. A mask it
has run is not run again. It has converged when its whole population
is one mask. Nelder–Mead and CMA-ES take masks too, rounding each
cell's number to a state, but they move poorly over states. A run's
points carry each mask's value; the GUI draws them as small grids, and
**Apply to the project** sets the masks with the parameters.

For example, a 2D monopole over a ground strip, its arm an 8 × 8 mask of
3 mm PEC pixels mirrored about the feed (32 free cells), resonates near
5.2 GHz with every pixel there. Asked for S11 below −10 dB over
3.0–3.4 GHz, a genetic run of 392 points (85 s on a GPU, four runs side
by side) meandered the arm and moved the resonance to 3.15 GHz, with
S11 from −11 to −5 dB over the band. A 2D discrete port's impedance
holds for 1 m along y, so the port here is 0.025 Ω: the arm's radiation
resistance over that length. Another 2,000 points from that mask lowered
the cost by under 3 %, so the arm's bandwidth, rather than the search,
is likely what keeps the band's edges above −10 dB.

In the GUI, **Duplicate** copies an optimization, and **Copy** and
**Paste** beside it, and beside its parameters and goals, carry them as
JSON, in the API's shape: between projects, or to edit them as text.

A cancelled run can be continued (**Continue the run**; `POST
/api/jobs/{id}/continue`). Its record goes on where it stopped, on its
own snapshot and job services; points the cancel cut off are
`cancelled` and do not count against the budget; the search starts over
from the best point so far.

### Verifying on a fine mesh

Points run on a coarse mesh to be cheap, and the mesh's error differs
from point to point: a search goes wherever it flatters the cost, such
as the narrowest gap its bounds allow. `verify` names a setup to trust,
such as the same setup with more cells per wavelength:

```json
"verify": { "setup": 1, "count": 1 }
```

Once a batch is scored, its `count` best points run on that setup too,
if they beat the best verified cost (the first batch's best always
does), queued ahead of the next batch. At each verified point every goal was
measured twice; the difference, fine − coarse, frequency by frequency,
is added to the goals of the points scored after it, taken from the
verified point nearest in the bounds, and the algorithm is told that
corrected cost (*output space mapping*). Only a verified point can be
the study's best, by its fine cost, and with every goal met the study
stops once a verified point meets them. Verifications are not counted
in the budget. Each point's record keeps its measured `report`, its
corrected `cost` and `corrected_by`, and its `verified` run with its own
report and cost; the GUI's view of a run adds a column of verified costs
and shows the best point's goals as verified beside the coarse ones
([design](../design/verified-optimization.md)).

### Keeping the mesh fixed

A rectilinear mesh puts lines where the geometry has edges and grades
the cells between them, so moving one edge can shift lines across the
whole model: two nearby points then differ by a new mesh as well as by
what moved, and the cost gets small steps of mesh noise that a search
can chase. `fixed_mesh` (off by default; *Keep the start point's mesh*
in the GUI, for solvers that can) meshes the search's start point, or
the project as it is when the client drives, once as the study starts,
and every point keeps those lines (`mesh_lines` in its job spec). A point
adds the lines its own geometry needs: an edge that moved gets a line,
and a kept line closer to it than half its own cell (or the minimum
cell) gives way, so that no sliver of a cell beside a moved edge
shortens the time step. A cell
larger than the point's materials allow, such as where a finer part
moved to, is filled as usual. A point with the start's values meshes
exactly as the start did. Verify runs mesh as usual, since they judge
the mesh's error.

```json
"fixed_mesh": true
```

A study does not survive its job service stopping: it ends as
interrupted, its record kept, and points that had not run fail.

## Example: an RFID tag in two bands

A UHF RFID tag's antenna must match its chip, whose impedance is
capacitive and changes with frequency. A tag sold worldwide should
work at 866 MHz (Europe) and 915 MHz (the US). The match is the power
wave reflected at the chip, `s = (Za − Zc*)/(Za + Zc)`, which is zero
at the conjugate match. 1 − |s|² is the share of power the chip takes.

The model is a thin-wire dipole of half-length `L`, fed through a
T-match: two wires at `z = ±a` lead out to `x = w`, where a discrete
port stands for the chip. The chip is taken as 15 Ω in series with
1.3 pF, so it is 15 − j141 Ω at 866 MHz and 15 − j134 Ω at 915 MHz.
Each band gets a goal of its own, with that band's chip impedance:

```json
{
  "name": "EU and US bands", "setup": 0,
  "parameters": [
    { "parameter": "L", "min": 50, "max": 110 },
    { "parameter": "a", "min": 5, "max": 40 },
    { "parameter": "w", "min": 3, "max": 20 }
  ],
  "goals": [
    { "measure": { "type": "network", "row": 0, "column": 0, "part": "db",
                   "load_impedances": [{ "re": 15, "im": -141.37 }],
                   "band": { "start": 0.866, "end": 0.866 } },
      "operator": "below", "target": -15 },
    { "measure": { "type": "network", "row": 0, "column": 0, "part": "db",
                   "load_impedances": [{ "re": 15, "im": -133.80 }],
                   "band": { "start": 0.915, "end": 0.915 } },
      "operator": "below", "target": -15 }
  ]
}
```

With each run taking 2 s on a GPU, Nelder–Mead converged in 90 points
(under 3 minutes) at L = 92, a = 10 and w = 11 mm, with |s| of −7.3 dB
and −11.9 dB. CMA-ES, given 240 points, found nearly the same design
(−7.6 and −12.4 dB), so this geometry can do no better. The chip takes
83 % and 94 % of the power in the two bands. Reaching −15 dB in both
would take another degree of freedom, such as a meander or a wider
conductor.

Instead of a chip impedance per goal, the port can carry the chip as
its [load](excitations.md#a-ports-load): the goals then need no
`load_impedances`, a band of any width follows the chip's impedance
across it, and the S-parameters chart shows the match to the chip.

Use `below` with a target for goals that must all be met. The first
attempt used `minimize` on both dB values instead. Their sum rewards
one deep notch more than two moderate matches, so it found −56 dB at
915 MHz and only −4.9 dB at 866 MHz. With `below`, the squared misses
pull both bands down together.
