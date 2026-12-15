# Jobs

A job runs one setup of one project. It is built from the project as it is
when submitted and never changes afterwards, so its results stay meaningful
when you keep editing.

## From setup to job

1. The client asks the editor for the **job spec**:
   `GET /api/projects/{id}/setups/{setup_id}/job-spec`. The editor builds
   the model from the current definition (updating the model first is not
   needed) and answers the spec, or `409` `not_runnable` with the issues
   when the setup cannot run.
2. The client posts the spec to the job service: `POST /api/jobs`. The job
   service checks it again, also against its solver's capabilities, and
   answers the queued job (`201`).

```
JobSpec {
    project      the project's saved form, complete and self-contained
    setup        the setup to run
    project_id   the editor's id, a label only (optional)
}
```

Anyone can build a spec: it is the [saved project file](files.md) plus a
setup id, so a script can run a project file without the editor.

| Answer | Meaning |
|---|---|
| `201` | Queued |
| `400` `invalid_request` | The spec is invalid, or the setup does not exist |
| `409` `not_runnable` | The setup cannot run; `issues` lists them, the solver's (`unsupported`, `invalid_setting`, `out_of_range`) included |
| `501` `no_solver` | The job service has no solver with the setup's solver id |

Errors are JSON with a `code`, as everywhere; see
[Scripting the API](scripting.md#errors).

`POST /api/jobs/check` takes the same spec and answers, without queueing,
what the setup's solver would refuse: a list of issues, empty when it
accepts the job. General model issues are left to the editor.

## States

```
queued ──▶ running ──▶ finished
   │          │  └───▶ failed
   └──────────┴──────▶ cancelled
```

- **Running** carries progress: the phase (`preparing`, `meshing`,
  `solving`, `post_processing`), the fraction done when known, the
  terminal being solved (`{ excitation, mode }`) and a message.
- **Failed** carries the error, such as a material leaving its allowed range
  during the run.
- **Cancelled** jobs have no results.

Jobs run one at a time by default (`--workers` for more), first in, first
out.

## Managing jobs

| Request | Effect |
|---|---|
| `GET /api/jobs` | Every job, newest first; `?project=<id>` for one project's |
| `GET /api/jobs/{id}` | One job |
| `POST /api/jobs/{id}/cancel` | A queued job ends at once; a running one at the solver's next check |
| `POST /api/jobs/{id}/rerun` | A new job from the same spec |
| `DELETE /api/jobs/{id}` | Deletes the job and its results (cancel a running one first) |

## Outdated jobs

A job records the project's **fingerprint** (a hash of its saved form) at
submission. While the open project's fingerprint differs, the job is
outdated: its results are for an earlier version of the project. The editor
sends the fingerprint with every change, so clients see it at once.

## After a restart

Jobs and their results are kept on disk. A job that was queued or running
when the job service stopped becomes failed ("interrupted") at the next
start, and can be rerun.
