# Expression runtime

`ExpressionRuntime` is a compiled snapshot of selected expressions from an
`Engine`. It is intended for repeated solver evaluations, while `Engine`
remains responsible for interactive parameter and expression editing.

## Lifecycle

1. Create and validate parameters and expressions in an `Engine`.
2. Build an `ExpressionRuntime` with the expression IDs required by the solver
   and the complete coordinate discretization for the run.
3. Evaluate the dependency groups needed by the solver.
4. Read outputs directly or fill solver-owned coordinate arrays.
5. Between solver runs, replace the complete coordinate discretization with
   `set_coordinates`. Expression programs remain compiled.

The selected expressions and their order are fixed for the lifetime of a
runtime. Duplicate expression IDs are allowed and produce duplicate output
bindings in the requested order. Reachable parameters and expressions are
compiled into topologically ordered entries with dense runtime IDs. Subsequent
changes to the source `Engine` do not affect an existing runtime.
`source_expression_id` maps any dense entry back to the Engine expression from
which it was compiled, including internal entries created for parameters.

Coordinates are owned by the runtime and stored internally as separate `x`,
`y`, and `z` arrays. Every coordinate is validated before construction or
replacement; a non-finite component rejects the complete operation. An empty
coordinate list is valid.

## Dependency groups and values

Every compiled entry belongs to one dependency class:

| Class | Depends on | Stored result |
| --- | --- | --- |
| Constant | no application variables | one scalar |
| Time | `$t` | one scalar |
| Space | `$x`, `$y`, or `$z` | one value per coordinate |
| Space-time | `$t` and a spatial variable | one value per coordinate |

Output values therefore use one of two shapes:

- `RuntimeValues::Uniform(value)` for constant and time-only expressions.
- `RuntimeValues::PerCoordinate(values)` for space and space-time expressions.

This avoids repeating a time-only or constant value for every mesh point. When
a solver needs a full coordinate array regardless of shape, `fill_output`
broadcasts a uniform value or copies a per-coordinate result. Its destination
must have exactly `coordinate_count()` elements.

An output has no readable value until its dynamic dependency group has been
successfully evaluated. Constants are available immediately. Output indices,
coordinate indices, and instruction indices in diagnostics are zero-based.

## Evaluation

- `evaluate_space()` forces all space-only entries for the current coordinates.
- `evaluate_time(t)` forces all time-only entries for `t`.
- `evaluate_time_space(t)` forces all space-time entries. It first evaluates
  missing space values and evaluates time values when `t` is new or unavailable.
- `evaluate_all(t)` forces space, time, and space-time entries.

Calling a forcing method reevaluates its named group even when its inputs are
unchanged. Replacing coordinates preserves constant and time-only results, but
invalidates space and space-time results. Forcing time invalidates space-time
results, and forcing space does the same.

Group readiness is tracked with generations, so invalidation is constant-time:
the runtime increments a group generation instead of clearing a flag for every
entry. A failed evaluation leaves that complete group unavailable, so partially
updated storage is never exposed as a valid result. Groups publish
independently: if `evaluate_all` or `evaluate_time_space` completes a
prerequisite group before a later group fails, the completed group remains
available. Evaluation errors do not roll back successful earlier groups.

All times, coordinates, intermediate results, and final results must be finite
`f64` values. Runtime numerical errors identify both the dense entry and its
source Engine expression, plus the failing instruction. Spatial evaluations
also identify a coordinate. Field bytecode executes one instruction over a
coordinate chunk before advancing to the next instruction, so the reported
coordinate is the first failure in bytecode execution order and is not
guaranteed to be the lowest coordinate that could fail.

Every successful Runtime value is bit-identical to Engine evaluation. Each
individual invalid operation also has the same numerical-error variant, but if
several operations are invalid at once, the Runtime reports the first one in
its build/group/chunk execution order. That selected error can differ from the
Engine's scalar, left-to-right selection without changing numerical semantics.
Power has canonical semantics shared by the Engine and Runtime: exact exponent
`2` uses multiplication, exact exponent `-1` uses reciprocal semantics, and
`^` and `pow()` report the same numerical-error variant.
