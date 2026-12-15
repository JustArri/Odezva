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

## Schema

The editor serves the file's JSON Schema (draft 2020-12) at
`GET /api/project-schema`, generated from the types a file is read into, so
it always matches what loads. A tool can check a project against it before
saving or submitting it:

```python
import json, requests
from jsonschema import Draft202012Validator

schema = requests.get("http://localhost:8081/api/project-schema").json()
Draft202012Validator(schema).validate(json.load(open("project.json")))
```

Loading checks more than a schema can: that every id refers to something,
names are unique and each expression belongs to one field. In the file,
fields hold expression ids; their sources are in `expressions`.
