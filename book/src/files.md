# Project files

A saved project is one JSON file: the project's definition, the same form a
[job spec](jobs.md) carries.

- Files live in `~/.local/share/odezva/projects/<project id>.json`, or in
  a folder below it (see [Folders](#folders)).
- `created` holds when the project was created, in UTC; files written
  without it still load. When a file was last saved is the file's own
  modification time, so saving changes nothing in the definition.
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

## Folders

Saved projects are organized in folders, which are plain directories of the
projects directory, nested as deep as wanted. A file is found by its id
wherever it is, so a tool may move files between folders itself; saving
writes over a project's file where it is, and a first save puts it in the
folder `POST /api/projects` named in its `folder` (which must exist; empty
or left out is the top), making that folder again if it was deleted
meanwhile. Folder names may not start with a dot (such directories are ignored)
or hold characters some systems refuse in file names.

| Request | Does |
|---|---|
| `POST /api/projects/{id}/save_as` | Saves an open project, as it is now, as a new project, `{"name": …, "folder"?: …}`, into a folder that exists (left out: the project's own) and opens the copy; answers its summary. The project itself stays open as it was, unsaved edits and jobs included; the copy has no jobs and no undo history |
| `GET /api/saved-projects` | Every saved project, by name, with its `folder` (`""` at the top, else a path such as `antennas/patches`), `dimension`, `created` and `modified` |
| `PUT /api/saved-projects/{id}/name` | Renames a project in its file; the body is the name as a JSON string. An open project is renamed too, its other edits left unsaved |
| `PUT /api/saved-projects/{id}/folder` | Moves a project into a folder that exists; the body is the path as a JSON string |
| `GET /api/project-folders` | Every folder's path, sorted |
| `POST /api/project-folders` | Creates a folder, `{"path": …}`, and those on the way |
| `POST /api/project-folders/rename` | Renames or moves a folder with all it holds, `{"from": …, "to": …}` |
| `DELETE /api/project-folders?path=…` | Deletes an empty folder; 409 when it holds anything |

Each of these sends a `SavedProjects` event on `/api/events`, so clients list
again. The GUI's project list shows the folders as a tree: a folder's
button makes a folder inside it, and projects and folders drag into another
folder (outlined while a drop would move them) or onto the list for the top.
Each project shows its dimension (1D, 2D or 3D), and its pencil renames
it. It sorts by name, last save or creation, and filters by name and folder.
The New project form picks the folder of the first save.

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
