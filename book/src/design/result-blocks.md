# A result as a block

*Proposal, accepted 2026-12-24; built 2026-12-24*, as [the
elements chapter](../project/elements.md#reading-a-file) describes. Asked on 2026-12-23: a job's S-parameters
brought into another project as a lumped element in one step, so a
simulated filter, matching network or antenna feed becomes one part of
a larger design. [Multiport blocks](multiport-blocks.md) are built, so
most of it exists already: the fit with poles shared by every entry,
passivity enforcement, the 3D step and the element.

## The pain

The path exists, but it takes five manual steps, and one of them loses
data without a word:

1. Export the S-matrix as Touchstone from the results view.
2. Save the file.
3. Build the element's JSON by hand through the API, because the GUI's
   Touchstone block loads only one-ports.
4. Give each port's path, again only through the API.
5. Find out from the model whether the fit holds.

Worse, the reader keeps only the first value of a version 2.0
`[Reference]` line. A result whose ports have different impedances
(a 50 Ω port and a 100 Ω differential line, written by our own
export as version 2.0) is read as if every port were the first's,
and its S is wrong.

## How others do it

- **CST Design Studio** links a 3D project as a block in a schematic
  (*CST Studio Suite block*). The block's ports are the project's
  ports, and the block re-runs the 3D solver when it needs results it
  lacks. A *Touchstone file block* holds one or more files of the same
  number of ports, with one of them active.
- **ADS and AWR** take a field solver's results as an S-parameter file
  component, or as a live link to their own EM solvers (Momentum,
  AXIEM). Port names come from the file's comments or the link.
- **scikit-rf** passes `Network` objects around, with port names as an
  attribute, and writes them into Touchstone comments.

A live link needs the solver inside the circuit tool. Here the project
editor and the job service are separate services, and a project reaches
a job as a snapshot. So a result comes in as a **copy of its data**,
like a maker's file. Re-running the source project is a new job, and its
result is brought in again.

## The file is the format

The exchange format is **Touchstone 2.0**, which our export already
writes, not a format of our own. Everything the block needs is in the
file or follows from it:

- **Port order and reference impedances**: `[Number of Ports]` and
  `[Reference]`.
- **Port names**: our export's `! Port 2: feed` comments. A file
  without them gets `Port 1`, `Port 2`, and so on.
- **The valid band**: the file's first and last frequency.
- **Passive and causal enough**: that is what the fit answers. A file
  that no passive fit within `error_limit` matches says so on reading,
  before anything is placed.

A maker's file, another simulator's file and one of our results then
take the same path in.

## Reading fixed

- **`[Reference]` per port**: the reader takes one impedance per port,
  over as many lines as it takes, as version 2.0 allows.
- **One impedance per block**: data whose ports have different
  impedances is renormalized on reading to the first port's impedance.
  This is exact. The block keeps one `reference_impedance`, against
  which its fit error is measured, so there is still one way to say
  what S refers to. The reading notes the renormalization.
- **Port names**: `! Port k: name` comments give a new `port_names` on
  the block. They are shown and only shown, like `source`: in the
  element's panel, in the model's labels (*Touchstone block 'LNA',
  port 2, feed*) and in the issues.
- **Mixed-mode files**: a version 2.0 file with `[Mixed-Mode Order]`
  (`D1,2 C1,2 S3`: a differential and a common mode of conductors 1
  and 2, and a single-ended port 3) is turned back into single-ended
  ports, one per conductor, by the standard mode transformation, its
  references with it (a differential mode's impedance is twice a
  single-ended port's, a common mode's half). It is then a block like
  any other, placed pad by pad. A file that holds only some of the
  modes of a pair, such as only the differential terms, has lost the
  mode conversion and can't be turned back: it is refused, saying so.

## One step in

The editor gets one request that reads a file into a block and checks
it:

```
POST /api/projects/{id}/touchstone-blocks/read
{ "file_name": "filter.ts", "content": "…", "terminals": [1, 3] }
→ { "circuit": { "type": "touchstone", "ports": 2, "port_names": [ "in", "out" ], … },
    "fit": { "order": 6, "error": 0.004, … },
    "notes": [ "S renormalized from 50 Ω, 100 Ω to 50 Ω" ],
    "nonreciprocity": 0.0 }
```

The editor reads, fits and enforces passivity, and changes nothing in
the project. **`terminals`**, the file's ports to keep in their order
(absent, all of them), makes a block of fewer ports: keeping part of an
S-matrix is exactly the network with the other ports matched, so a
coupler's isolated port or a waveguide's higher modes can be left
terminated. It answers 400 with the reason for a file it can't read,
or for one with no passive fit, which names the worst frequency. It
uses the same reader as part models, so every file comes in through one
reader.

**In the GUI:**

- **The elements editor's Touchstone block** loads any `.sNp` or `.ts`
  file through this request, not only one-ports. A block of N ports
  shows N paths, each with its port's name. The first path is the
  element's `position` and `end`, and the others are its `ports`. Each
  point takes coordinates or an anchor, as the element's own do. The
  fit's line shows its order, error and band before the element is
  made.
- **The S-parameters view gets *Use as a block…*** beside its
  Touchstone button. It takes the S-matrix the view shows, from the
  sweep point it shows, as a version 2.0 file. It then asks which open
  project to use, the same project included, and opens that project's
  new-element form with the block loaded and its ports named. You place
  the ports, and the element is made. The file passes through the GUI,
  which already talks to both services, so neither service calls the
  other.
- **Which terminals** come in is asked first, each named as the result
  names it (*feed, mode 2*). Every port's first mode is checked; higher
  modes and ports you don't want are left matched.
- **A 1D or 2D project** takes one-port blocks only, as now. Using a
  multiport result there says so.

## Where it can mislead

- **Below the first frequency** the fit extrapolates. FDTD results
  start above 0 Hz, so a block's DC behavior is the fit's guess. The
  model's `model_band` warning already covers the frequencies of
  interest. A block used beyond its file's band now warns too:
  `block_band`, naming the band.
- **A run stopped before its energy decayed** gives ringing S. The fit
  smooths it into poles that are not the structure's. The export's
  comments gain how the run stopped: its energy decayed to the stop's
  level, or its duration ran out first. A job that doesn't record this
  yet starts to. On reading, a file of ours whose run ran out of time
  first gets a note. Other files have no such line and get no note.
- **A higher mode as a lumped port**: a block's port is a voltage
  across an edge and a current through it, which stands for one
  TEM-like wave: a discrete port, a coax or microstrip line's
  fundamental mode, or a waveguide's first mode referred to its line
  impedance. A waveguide's TE₂₀ has no voltage between two points. A
  terminal whose name says mode 2 or above, kept as a block port, gets
  a note.
- **The source project changes**: the block is a copy. Its `source`
  names the job and the output, so you can see where it came from;
  bringing in a newer result replaces the circuit's data, and the ports
  stay.

## Phases

1. **Reading**: `[Reference]` per port with renormalization, `port_names`
   from comments, mixed-mode files, and how the run stopped in the
   export's comments. Tests: a 50 Ω / 100 Ω version 2.0 file read
   against the same network renormalized by hand; a known single-ended
   four-port turned mixed-mode by hand and read back; a partial
   mixed-mode file refused; and our own export read back with its
   names.
2. **The request**: the editor reads, fits and checks a file, keeps the
   terminals asked for, and gives the `block_band` warning. Tests: a
   good file, one with no passive fit, one of our exports that stopped
   early, and a coupler kept as three ports against the four-port with
   its fourth matched.
3. **The GUI**: multiport files in the elements editor with a path per
   port, and *Use as a block…* in the S-parameters view. Tried end to
   end: a strip-line filter simulated, used as a block in a second
   project between two discrete ports, and that project's S compared
   with the first's.

## As built

- The answer gives `nonreciprocity`, the largest |Sᵢⱼ − Sⱼᵢ|, rather
  than a flag, so the GUI can say how far off a file is.
- *How the run stopped* is told only when it matters: a run whose
  energy had not decayed to the stop's level when it ended has a
  `! Warning:` comment, and reading it gives a note. A run that decayed
  adds nothing.
- *Use as a block…* makes the element in the other project at once,
  named *block N*, with the file waiting in its form for the ports to
  be ticked; until then it is a 50 Ω resistor. The new ports start a
  millimeter apart along x, to be placed.
- A multiport file in a 1D or 2D project reads with a note, not a
  refusal, so the GUI can still show its ports and keep one.
- Tried end to end: a strip line with a parallel 100 Ω, 0.5 pF element
  between two discrete ports, its S used as a two-port block between
  the same ports in a second project. The second run's S matched the
  line model with the first run's S as the block within 0.0012.

## Not proposed

- **A live link** that re-runs the source project when the block needs
  it, as CST's project blocks do. It needs the editor to drive jobs.
  Revisit once [split jobs](roadmap.md) coordinate across projects.
- **Parameters through the block**: CST's parameterized blocks expose a
  sub-project's parameters. Here a sweep over the source project, with
  one block per point, covers it once sweeps over choices exist.
- **A file format of our own**: Touchstone 2.0 with comments carries
  everything needed, and every RF tool reads it.
- **Mixed-mode results**: our own results stay single-ended. Viewing
  and exporting S_dd, S_cc and S_cd for port pairs you name is the
  roadmap's mixed-mode S-parameters, a view of the same S; a
  differential port as one element port waits for multi-conductor
  ports.
- **Modal blocks**: a block coupled through a port's face mode by mode,
  as a waveguide port is, so a multimode result connects to a
  waveguide in the other project. Later, with a use.
