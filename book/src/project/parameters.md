# Parameters

A parameter is a named expression that other fields use: `d = 10`, then an
object's end is `30 + d`. Changing `d` changes everything that uses it, which
is how you study variations of a design.

```json
{ "name": "d", "expression": "10", "description": "slab thickness" }
```

- **Names** are identifiers (letters, digits and underscores, not starting
  with a digit), unique in the project, and not one of the built-in
  constants (`PI`, `C_0`, …).
- **Expressions** may use other parameters, in any order; a cycle (`a = b`,
  `b = a`) is an error on both.
- An invalid expression is accepted and reported in the parameter's value,
  so you can fix it later; fields using it report it too.
- A parameter may use `$t`, `$x`, `$y` or `$z`. Whether that is allowed
  depends on where it is used: a material property may vary, an object's
  position may not (see
  [application variables](expressions.md#application-variables)).
- Editing a parameter re-evaluates every field that uses it. The editor's
  `Parameters` event carries the parameters; clients refetch the rest.
- Deleting a parameter that fields use leaves those fields with an
  "unknown parameter" error.
