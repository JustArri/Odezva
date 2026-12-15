# Project files

A saved project is one JSON file: the project's definition, the same form a
[job spec](jobs.md) carries.

- Files live in `~/.local/share/odezva/projects/<project id>.json`.
- Every file has a `version` at its root. Loading reads it, and later
  releases will migrate older files step by step to the current layout. A
  file with an unknown or missing version is refused.
- After loading, the whole definition is validated (ids, references between
  sections, which expression belongs to which field) and refused if broken,
  never loaded half-broken.
- Expressions are stored as their source; values are computed on load.

Until the first release the format stays at version 1 and may change
without migrations, so files saved by an older development build may not
load.

Other tools may write project files: the format is a public contract, like
the APIs.
