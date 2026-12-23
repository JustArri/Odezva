# License

Odezva is licensed under the
[PolyForm Noncommercial License 1.0.0](https://polyformproject.org/licenses/noncommercial/1.0.0):
[`LICENSE.md`](https://github.com/SuperiorArri/Odezva/blob/main/LICENSE.md)
holds its terms, under the licensor's required notice.

- **Free for noncommercial purposes**: personal study, research and
  experiments for public knowledge, hobby projects, and any use by a
  charity, school, public research body, public safety or health
  organization, environmental body or government institution, however it
  is funded.
- **Commercial use needs a separate license** from the licensor.
- Anyone who passes on a copy, changed or not, passes on the terms (or
  their URL) and the `Required Notice:` line with it.
- Every crate's `Cargo.toml` and the GUI's `package.json` give it as
  `PolyForm-Noncommercial-1.0.0`.

## In every copy

Each program carries the license, so a copy tells what it may be used for
and can be traced to the terms it was made under:

- **A stamp**: the license file and the commit the program was built
  from, whole between `-----BEGIN ODEZVA LICENSE STAMP-----` and
  `-----END ODEZVA LICENSE STAMP-----`, in every binary, stripped release
  builds too. `strings odezva-editor | grep -A2 'BEGIN ODEZVA LICENSE'`
  finds it.
- **`--license`** prints the terms and the copy's version and commit;
  **`--version`** names the commit and the license.
- **At start** the editor, the job service, the GUI server and the MCP
  bridge log a warning with the license. Solvers give theirs only when
  asked, since their log is a job's.
- **`GET /api/license`** on the editor and the job service gives it as
  JSON: SPDX identifier, name, URL, required notice, the version and
  commit, and the full text.
- **The GUI** shows a notice bar until it is acknowledged in the browser,
  the license in its connection tooltip, and the full terms under
  Settings, License.

A build records its commit when `ODEZVA_COMMIT` is set, such as
`ODEZVA_COMMIT=$(git rev-parse --short=12 HEAD) cargo build --release`;
without it, as when the sources are copied to a build machine without
their history, the commit reads `unrecorded`.
