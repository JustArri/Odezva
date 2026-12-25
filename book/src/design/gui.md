# Odezva GUI

Status: accepted (2026-12-14); its steps 1–7 done, and the GUI grown since
with each feature (see [the GUI](../gui.md)).

The GUI is one more client of the HTTP API that agents and scripts use. It
adds no endpoints of its own: anything the GUI can do, a script can do the
same way, and the GUI shows changes that scripts make while it is open.

## Stack

The same as aaw, which works and which the API already follows:

- **Backend:** two services, `odezva-editor` and `odezva-runtime` (Rust,
  Axum 0.8, utoipa), and `odezva-app`, which serves the built front end from
  the binary (`rust-embed`, with an `index.html` fallback for client routes)
  and `/config.json` with the services' addresses. See "Services" in
  `project-model.md`.
- **Front end:** SvelteKit 2 with Svelte 5 runes, `adapter-static` (a
  single-page app, no server rendering), TypeScript, Tailwind CSS 4, bun.
- **API client:** generated from the OpenAPI document by orval (`fetch`
  client), one per service: `--openapi` writes `openapi-editor.json` and
  `openapi-runtime.json`, orval writes `src/lib/generated/editor` and
  `src/lib/generated/runtime`. A schema change breaks `svelte-check`, not
  the user.
- **Live updates:** each service's `/api/events` SSE stream (the editor's
  project changes; the runtime's job states and progress), as in aaw. The
  top bar shows one dot: green when both services are connected, orange
  while one is unreachable (or connecting), red when neither is; hovering
  names each service with its address.

Additions to the aaw stack, for what a field solver needs:

- **Charts: uPlot.** Canvas, about 50 KB, fast with 10⁵-point time
  signals, built-in zoom and cursor. Probe signals, spectra, S-parameters
  (dB and phase) and field profiles all fit it. A Smith chart, when wanted,
  is a small custom canvas.
- **Arrays as `.npy`.** Results are fetched with `Accept: application/x-npy`
  and parsed in the browser into typed arrays (a small reader, the format
  is simple), not as JSON numbers: a 20 000-step probe or a field series is
  much smaller and faster that way.
- **Geometry view per dimension.** 1D is an SVG strip along z, 2D an SVG
  canvas of the x–z plane, 3D a three.js perspective view
  (`Canvas3D.svelte`, the math in `solids.ts`). three.js is plain, without
  Threlte: one component builds its scene from the project. It loads as
  its own chunk (about 600 KB) only when a 3D project is open.

- **Tests.** Plain functions (the tree's rules, expressions, units) have
  `bun test` tests beside them in `src`. What only shows when the app runs
  (a click in the 3D view that must reach the tree, a part hidden with its
  element, a quick second edit, a download) has Playwright tests in
  `e2e/`, run with `bun run test:e2e` after `bunx vite build` and
  `cargo build --release`. `e2e/run.sh` starts an editor, a job service
  and the app of their own on ports 8194–8196 (`E2E_PORT` moves them),
  the editor's projects in a fresh temporary directory, so no saved
  project is ever seen; the tests set projects up through the editor's
  API and drive the GUI in headless Chromium. Playwright runs under bun,
  which is why the script, not Playwright's `webServer`, starts the
  servers: its readiness check stalls under bun. `bunx playwright install
  chromium` fetches the browser (`PLAYWRIGHT_BROWSERS_PATH` keeps it
  elsewhere), and Linux needs its libraries (`playwright install-deps`
  lists them). Each test of a fixed bug was run once against the code
  without its fix, to see it fail.

Not proposed: a desktop shell (Tauri) or a native toolkit. The browser
client served by the binary is enough now and keeps one code path; Tauri
can wrap the same build later if a desktop app is wanted.

## Layout

```
┌──────────────────────────────────────────────────────────────────────┐
│ Odezva   [Slab ×] [Filter ×] [+]            dirty ● [Check project]  │  project tabs
├──────────────┬───────────────────────────────────────────────────────┤
│ Project      │  geometry view: z strip with objects (material         │
│ Materials    │  colors), padding, boundaries, ports, plane waves,    │
│ Domain       │  probes                                                │
│ Geometry     ├───────────────────────────────────────────────────────┤
│ Signals      │  editor of the selected section: a table of the        │
│ Excitations  │  entities and a form for the selected one              │
│ Outputs      │                                                        │
│ Setups       │                                                        │
│ Jobs         │                                                        │
│ Results      │                                                        │
├──────────────┴───────────────────────────────────────────────────────┤
│ Issues (3) · Jobs · Parameters  │  td #4 running 42 % · td #3 finished │  bottom panel
└──────────────────────────────────────────────────────────────────────┘
```

- **Several open projects** as tabs; a start page lists saved projects
  (open, create, delete) and open ones.
- **Dirty workflow:** edits mark the project dirty; the model (issues,
  values the geometry view draws) changes only on **Check project** (updating the model), as the
  API does. The tab shows the state.
- **Expression fields:** one input component for every expression: the
  source text, the evaluated value with its unit (project units), and the
  field's error (syntax, unknown parameter, out of range) inline. Values
  that vary with `$t`/`$z` show as such.
- **Issues panel:** model and setup issues, each linking to the entity and
  field it names.
- **Selection is shared:** selecting an object, port or probe in the
  geometry view selects it in its editor and back.

## Solvers

The top bar's chip icon opens `/solvers`: the solvers the job service
hosts, each with its name, version, id and description, and a table of what
each supports, built from the generated enums so new values appear as rows.
The list is fetched whenever the job service (re)connects
(`state/solvers.svelte.ts`).

## Results

- **Jobs:** per project, with live state and progress (SSE), cancel, rerun,
  delete, and an *outdated* mark when the project changed since.
- **Probes:** time signal; spectrum in any of the complex views.
- **Field monitors:** a frequency snapshot as |·|, real and imaginary parts
  along z, drawn over the geometry; a time series with a time slider and
  play.
- **S-parameters:** chosen entries in any of the complex views, VSWR,
  impedance and the Smith chart among them.
- **Complex views:** magnitude in dB or linear, phase wrapped or
  unwrapped, real and imaginary parts, group delay and polar for any
  complex result; VSWR, impedance and the Smith chart for S-parameters.
  Each kind of chart remembers its view. Axes scale automatically or to
  typed limits.
- Every dataset can be downloaded as `.npy`.

## State in the front end

- One store per open project: the project as the API returns it, replaced
  piece by piece from `ProjectChange` events (they carry the new data); a
  revision gap or reconnect refetches the project.
- Edits call the API and wait for its event, so the GUI and scripts edit
  the same way and see each other's changes.
- Jobs and their progress come from `Job` and `JobProgress` events.
- Undo and redo live only in the GUI (`state/history.svelte.ts`), one
  history per open project, lost on reload or close. The editor keeps no
  history: the project holds only what it is, not how it got there. Every
  edit goes through `lib/edits.ts`, which sends it and records how to undo
  it with ordinary API calls: an update sends the previous fields back, a
  delete recreates the entity (steps follow its new id). Edits made
  together (a drag, a split) are one step. Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y
  work outside text fields; the buttons sit in the project bar. A step
  whose target was changed meanwhile by a script may fail; it is then
  dropped and its error shown.
- Leaving or reloading the page while an open project is unsaved asks
  first (the browser's own prompt). The edits would stay in the editor,
  but the undo history would not.

## Layout of the code

```
odezva-app/
├── frontend/            SvelteKit app (bun)
│   ├── src/lib/generated  orval output (not edited by hand)
│   ├── src/lib/api        events stream, npy reader, request helpers
│   ├── src/lib/state      open projects, jobs, undo history
│   ├── src/lib/components shared inputs, charts, geometry view
│   └── src/routes         start page, /projects/[id]/[section]
└── src/frontend.rs      embedded assets
```

`bun run build` makes `frontend/build` (it first regenerates
`openapi.json` and the client); no Rust build script runs bun. Release
builds embed `frontend/build`; debug builds read it from disk at run time,
so a rebuilt front end shows on reload. Without a build, every page says
how to make one, and the Rust build still succeeds.

Development: `scripts/dev.sh` builds the editor, the job services and
the solvers once, writes the GUI's API clients with those programs, and
runs them with the GUI's dev server, with prefixed output; Ctrl+C stops all three, and
when one exits the others stop too (`EDITOR_BIND`, `RUNTIME_BIND` and
`GUI_PORT` for other addresses).
Separately: run the services (`cargo run -p odezva-editor`, port 8081;
`cargo run -p odezva-runtime`, port 8082) and `bun run dev` in
`odezva-app/frontend` (port 5173), or `bun run build` and run the app
(`cargo run -p odezva-app`, port 8080; `--editor` and `--runtime` take
other addresses). `bun run check` and
`bun run lint` check the front end.

### Decisions in step 1

- **Errors:** the API answers errors as plain text. The generated client
  goes through `apiFetch` (`src/lib/api/fetch.ts`, an orval mutator), which
  returns `{ data, status, headers }` and throws `ApiError` (status and the
  server's message) or `OfflineError`, so callers use `try`/`catch`.
- **Connection:** one loop asks `/api/version`, then holds the event
  stream; state modules register `onNotification` handlers and `onResync`
  refetches, which run whenever the stream (re)opens. A dropped stream
  shows *Server unreachable* and retries every 3 s.
- **Colors** are CSS variables by role (`canvas`, `panel`, `raised`,
  `line`, `fg`, `muted`, `accent`, `ok`, `warn`, `danger`), swapped by the
  `.dark` class; the theme (auto, light, dark) is kept in local storage.
- The OpenAPI document is titled *Odezva API* and carries the app version.

### Decisions in step 2

- **Project section:** a *Project* entry heads the navigation, for units
  and the frequencies of interest; issues about them link there.
- **Project store** (`state/project.svelte.ts`): the project's details and
  last model, patched from events. A `Parameters` change refetches the
  project, since the fields that use the parameters were re-evaluated and
  the event does not carry them.
- **Saved projects** can be deleted: `DELETE /api/saved-projects/{id}`
  removes the file, and answers 409 while the project is open.
- **Saved projects' folders** (`SavedProjects.svelte`): the list is a tree
  of folders, collapsed ones remembered in local storage with the sort.
  Projects move by a folder menu on each row or by dragging onto a folder
  or the list; a folder renames by its path, so a rename can also move it.
- **Close** asks whether to save first; the API cannot tell whether a
  project has unsaved edits, so the GUI always asks.
- **Check project** (updating the model) switches the bottom panel to *Issues*. Issues of an
  outdated model stay, marked as such.
- Generated response types include error statuses; `ok()` narrows them to
  the success variants, which `apiFetch` guarantees.
- Fixed in the API spec: unit enums now list their wire names (`mm`,
  `GHz`, …) rather than the Rust variant names, and the rename body is a
  JSON string.

### Decisions in step 3

- **Expression input** (`components/ExprInput.svelte`): commits on Enter
  or blur, reverts on Escape, and shows the value with its unit, `~ $t, $z`
  for a varying value (the value at zero in a tooltip), or the error under
  the field. It suggests parameters (with their values), the built-in
  constants and functions, and after `$` the variables; ↑/↓ choose, Tab or
  Enter insert (functions with their `(`). The list is the client's copy of
  the engine's built-ins (`lib/expressions.ts`); the server checks whether
  a field allows a variable.
- **The project store reaches nested inputs by context**
  (`state/context.ts`), so any field can suggest the project's parameters.
- **Parameters editor:** a table edited in place (name, expression,
  description), a filter, an add row and delete with confirmation. It is
  a tab of the bottom panel, not a section, so parameters can be edited
  from any section; its badge counts parameters with errors.
- **A project opens on Geometry**, so what it is about shows at once.
- A rejected value stays in its field with the server's message; after
  Enter the focus returns, so Escape reverts it.

### Decisions in step 4

- **Entity editors** (materials, objects) are a list and a form for the
  selected entry. The selection is the section URL's `?id=`, so it survives
  reloads and links; the geometry view selects the same way.
- **The geometry view draws the definition**, not the last model: object
  bounds and padding as they evaluate now, so edits show at once. Issues
  still come from the model. It draws the background (padding hatched),
  objects in their material colors (translucent, so overlaps show), each
  face's boundary and a z axis; clicking an object selects it, clicking the
  background opens the domain.
- **Editing in the 1D view:** drags are free by default: they do not snap,
  and an object slides over others (it is drawn on top while moving), so
  it can be put between two others. Where objects overlap, the one later
  in the geometry list wins (see [2D projects](project-2d.md)).
  Dragging an edge moves one object's end: dragging right moves the
  starts there, left the ends. With Ctrl, drags align instead: they snap to
  the other ends within 6 px, else to a 1-2-5 grid of about 8 px; an edge
  moves every object end there (touching objects stay touching); an object
  pushes the neighbor it moves into and leaves the other behind; and drags
  stop where an object would cross another's end. A drag never turns an
  object inside out, and Escape cancels. Ctrl is read on every move, so it
  can be pressed mid-drag: it then snaps and stops from where the drag is
  now, without pushing neighbors, rather than jumping back to the ends
  near the starting place. Each changed object gets both bounds in one edit,
  written to a pixel's precision, or exactly when snapped to another end.
  Only plain numbers move: an end such as `30 + d` refuses, and says so.
  Double-clicking an object splits it there (the new part keeps its
  material and end expression and takes the next number of its name); the
  + in the strip's margin adds an object after the last, and the bin (or
  Delete on a clicked object) deletes the selected one after asking. Alt is
  not used: desktops such as KDE take Alt-drag to move windows.
  Field probes drag the same way, alone and within the domain, snapping to
  object ends or the grid with Ctrl; a position such as `d + 15` refuses.
  Double-clicking splits at the pointer, or on the grid with Ctrl.
- **View:** free, per project and remembered in the browser
  (`odezva-layout`). It starts framing the domain, padding included, then
  stays where it is put, through edits too, so objects can be dragged into
  empty space and gaps left between them. The mouse wheel zooms around the
  pointer; a sideways scroll (or Shift with the wheel) pans, and so does
  dragging with the middle button anywhere or with the left one on the
  axis and empty space. *Reset view* in the strip's margin frames the
  domain again. Drawing is cut at
  the plot's ends.
- **Materials** send their whole kind on every edit (the API replaces
  `kind`); dispersion terms are added, edited and removed in the form.
  Built-in materials offer only name and color. Delete is disabled while
  the domain or an object uses the material.
- **Periodic faces** are set in pairs by the domain editor.
- The event stream starts with a comment, so proxies that hold headers
  until the body starts (Vite's dev proxy) open it at once.

### Decisions in step 5

- **Signal preview from the server:** `GET …/signals/{id}/preview` samples
  the waveform with the solver's own code (moved to
  `odezva_core::waveform`), so the GUI never re-implements signal shapes.
  The editor draws the waveform and the spectrum in dB with the frequency
  range shaded, as small SVG charts; uPlot comes with results (step 7).
- **Edits send whole kinds** built by `toSource` (`lib/source.ts`), which
  turns any `…ExprInfo` into its request form; `withValue` replaces one
  field. Changing a type sends that type's defaults.
- **Optional fields** (a port's reference impedance, a solver setting left
  at its default) show their default in words, with *Set* beside the
  label, or × to drop the value.
- **Lists of ports or excitations** (S-parameters, setups) are a checkbox
  *every …* (absent in the API) or an explicit list.
- **The geometry view** also draws excitations at the faces they enter
  through (ports and plane waves, stacked) and probes at their positions;
  each selects its entity. Issue links select their entity too.
- **The setup form is built from the solver's settings** (`lib/settings.ts`):
  groups, labels, units (the project's for the setting's quantity), defaults
  and conditions (`when`). Range checks show under the input at once; the
  job service's `POST /api/jobs/check` runs 300 ms after each change and
  its issues (what the solver does not support) join the model's setup
  issues. Switching solver keeps the settings the new one also takes
  (`carryOver`); settings it does not take are listed with *Remove*.
- The Solvers page gives each solver a card with its capabilities by group
  and its settings (key, kind, range, SI default), and each mesher a card
  of its own. Cards start closed, showing a one-line summary and the
  description, so the list stays short as solvers are added.

### Decisions in step 6

- **Outdated live:** summaries and `ProjectChange` events carry the
  project's fingerprint, and the GUI compares it with each job's, so jobs
  turn outdated (and back, after an undo) as edits arrive. A new
  `JobDeleted` event keeps every client's list right when a script deletes a
  job.
- **Run** sits in the project bar (with a setup choice when there are
  several), in each setup's form and in the Jobs section. It opens the new
  job. A refused run lists its issues by entity in a dialog.
- **Rerun** repeats a job's snapshot; an outdated job also offers *Run again
  with the current project*.
- The Jobs section lists the project's jobs with state, age, duration and
  actions; the selected job shows progress, times, its error and the
  results it produced, which step 7 charts.

### Decisions in step 7

- **Arrays as `.npy`, cached:** `lib/api/npy.ts` reads the `<f8`/`<c16`
  files the server writes into a `Float64Array` (complex interleaved);
  `lib/results.ts` fetches them with `Accept: application/x-npy` and keeps
  the last 24 for the session, since results never change.
- **Series a few frames at a time:** a field or scalar series is not
  fetched whole (a monitor of the whole domain over time can take
  gigabytes). `lib/seriesFrames.ts` fetches chunks of about 8 MB per
  component around the frame shown, two ahead as playback goes on, and
  keeps about 128 MB of them; the color scale comes from the `extent`
  endpoint, so it holds still before every frame has loaded. Until a
  frame arrives, the last one shown stays. For the dielectric lens's
  monitor (2.4 MB a frame over three components) the loader keeps up with
  about 80 frames a second.
- **One uPlot wrapper** (`Plot.svelte`) for every result chart: it reads the
  theme's colors and redraws when the theme changes, follows its width,
  shades x ranges behind the curves and takes new data without rebuilding,
  so a field series plays smoothly. Drag zooms, double-click resets. Signal
  previews keep their small SVG chart.
- **The Results section** picks a finished job (`?job=`, newest by
  default) and one of its results (`?id=`, the index in the job's results):
  - probes: the time signal and its spectrum, in a complex view, with the
    frequencies of interest shaded;
  - monitors: a snapshot's |·|, Re and Im, and a series with a time slider
    and play, its y range fixed to the series' peak; both over the objects
    in their material colors, one component at a time (those with data);
  - S-parameters: chosen entries (default: port 1 excited) in a complex
    view, with each port's reference impedance.
- Values are shown in the project's display units; the drawn geometry and
  names are the project's current ones, so an outdated job says so.
- **Downloads** save each array as `<result>-<array>.npy`; a JSON link
  beside each gives the same array for a quick look or a script.

### Polishing

- **Space:** the geometry strip shows only on sections whose entities it
  draws (parameters, materials, domain, objects, excitations, outputs), with
  a toggle in the project bar. The bottom panel collapses (its chevron, or
  its active tab) and resizes by its top edge. Both choices are remembered
  in `localStorage` (`odezva-layout`). Run lives in the project bar and
  setup forms only.
- **Shared look:** `app.css` defines `.control`/`.control-box` (inputs,
  selects), `.btn` with `-primary`/`-secondary`/`-ghost`/`-danger`/`-sm`,
  `.label` and `.eyebrow`; every editor uses them, so they share one height,
  focus ring and radius. Inter is bundled (`@fontsource-variable/inter`).
- **Save** is grayed out while the project matches its file (the API's
  `unsaved` flag); closing such a project does not ask.
- **Parameters:** the row for a new parameter is the table's last row, in
  its columns (Enter adds it); Escape clears the filter.
- **Dialogs** open with the primary choice focused, or Cancel when a choice
  is destructive, so Enter never deletes; Escape or a click on the backdrop
  cancels. A tone icon marks warnings, and they fade in unless reduced
  motion is asked for.
- **Wording:** solver progress is in the project's time unit with four
  significant digits, and its fraction is unknown (a busy bar, not 0 %)
  while the signal still feeds energy in; durations under a second read
  "< 1 s"; unreadable saved files say why. British spelling with -ize, as in
  the docs.
- **Settings page** (`/settings`, the gear in the top bar): theme and accent
  color, as in aaw, remembered in `localStorage` (`odezva-theme`,
  `odezva-accent`). The default accent is each theme's own blue; a chosen one
  sets `--accent-rgb` and the `custom-accent` class, and the light theme
  darkens it (72 %) so text in it stays readable. Text on the accent turns
  black or white by luminance. Charts re-read their colors when it changes.
- **Narrow windows:** the model status text hides below 1024 px (the Update
  model button's color and tooltip still say it); editor headers wrap
  instead of squeezing the name field.

## Steps

1. (Done.) **Scaffold:** SvelteKit, Tailwind, orval from `generate-api`, embedded
   serving with fallback, dev proxy to the app, `check`/`lint`, the event
   stream and the app shell (tabs, navigation, bottom panel).
2. (Done.) **Projects:** start page, create, open, save, close, rename, units,
   frequencies of interest, dirty state and Update model, issues panel.
3. (Done.) **Expression input and parameters.**
4. (Done.) **Materials** (with dispersion terms), **domain** (extent, padding,
   background, boundaries), **objects**, and the 1D geometry view with
   selection.
5. (Done.) **Signals** (with a waveform preview), **excitations**, **outputs**,
   **setups**.
6. (Done.) **Jobs:** run, live progress, cancel, rerun, delete, outdated.
7. (Done.) **Results:** npy reader, uPlot charts for probes, spectra, monitors and
   S-parameters, downloads.

Each step ends usable and checked in the browser against a running app.
