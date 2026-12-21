# Matching networks

An antenna rarely has the impedance of the line or chip that feeds it. A
matching network of a few lumped parts or line sections, between the feed
and the antenna port, transforms one into the other over the bands that
matter. Since the network is linear and sits outside the field model, its
effect follows from the antenna's stored S-matrix alone: designing,
tuning and optimizing it takes no further field run.

## What others do

- **CST Studio Suite**: the 3D result becomes a block in the schematic
  (Design Studio). L, C and line parts are drawn between it and an
  external port, tuned by hand or by the schematic's optimizer, which
  runs on the circuit alone. *Combine Results* feeds the circuit's
  excitation back to the 3D block, so far fields, efficiencies and losses
  include the network. The examples (a phone's broadband match, a patch
  with optimized transformers, an RFID tag matched to its chip's
  Touchstone file) all go this way. The *Bandwidth Potential* template
  tries the eight two-part L/C topologies at each frequency, keeps the
  one that matches with the widest bandwidth at a given level, and
  records the bandwidth, the topology and its values; sweeps and goals
  can use it.
- **Optenni Lab** synthesizes networks: it searches topologies of
  several parts for many bands at once and for several ports. It picks
  real parts from manufacturers' libraries (their S-parameter models and
  losses), ranks circuits by total efficiency, and checks tolerances.
- **Keysight ADS** has a *Smith Chart Utility*, where series and shunt
  parts are placed by hand and their arcs drawn as they go, and an
  *Impedance Matching* utility for L, Pi, T and multi-section networks;
  **Cadence AWR's** *iMatch* is similar. Both tune by sliders and
  optimize on the schematic.
- **HFSS** links the field result to a circuit design (Nexxim) and
  optimizes it there; **scikit-rf** cascades networks in a script.

What they share: the network lives beside the field result, its parts
are tuned and optimized against the stored S, and only the final design
goes back to the fields. Better than CST's two-part template is
Optenni's idea of searching several parts over several bands and ranking
by efficiency with real losses, rather than bandwidth at one frequency.

## Proposal

### Matching networks in the project

A new project entity, beside sweeps and optimizations, since it is part
of the design and optimizations vary it:

```json
{ "id": 0, "name": "chip match", "port": 0, "mode": 0,
  "source": "load",
  "parts": [
    { "place": "shunt",  "part": { "type": "inductor",  "value": "Lm", "q": "40" } },
    { "place": "series", "part": { "type": "capacitor", "value": "2.2" } }
  ] }
```

- `port` and `mode`: the antenna's terminal it feeds.
- `source`: what drives the network from the other side: `reference`
  (the port's own impedance), `load` (the port's [load](../project/excitations.md#a-ports-load),
  such as a chip) or `{ "impedance": "50" }`.
- `parts`: in order from the source to the antenna, each `series` or
  `shunt`:
  - `inductor`, `capacitor`, `resistor`, with an optional Q (at a
    frequency) or ESR for loss;
  - `line`: impedance, length and effective permittivity, with loss;
  - `stub`: an open or shorted line, `series` or `shunt`;
  - `transformer`: a turns ratio;
  - `block`: a Touchstone two-port, such as a vendor's model of a real
    part, as [Touchstone blocks](touchstone-blocks.md) are read.
- Values are expressions of the project's parameters, so sweeps and
  optimizations can vary them.

The model's fingerprint leaves the networks out. A point that changes
only parameters the networks use therefore has the model of an earlier
job, and needs no run (see [Optimization](#optimization)).

### Evaluation

The job service evaluates networks on a stored S-matrix, as it
[renormalizes S](network-parameters.md). Each network is a two-port,
cascaded from its parts' ABCD matrices; the networks of all ports form a
block-diagonal 2n-port connected to the antenna's S (Redheffer's star
product):

S′ = N₁₁ + N₁₂ Sₐ (I − N₂₂ Sₐ)⁻¹ N₂₁

with the network ports facing the source referred to the source
impedances (as power waves for a complex load) and those facing the
antenna referred to the ports' references. Ports without a network pass
straight through. That gives:

- the matched S at the sources;
- the network's efficiency: the power reaching the antenna over the
  power accepted at the source, which falls with the parts' losses;
- the waves at the antenna's ports, aₐ = (I − N₂₂ Sₐ)⁻¹ N₂₁ aₛ, which
  weight the stored per-port fields, far fields and powers into the
  matched ones (CST's *Combine Results*). For one port it is a scale
  factor per frequency; with several it is a weighted sum, as active
  S-parameters are. Realized gain and total efficiency then include the
  match and the network's loss.

```
POST /api/jobs/{job}/results/{output}/matched
{ "networks": [ … evaluated, in SI ], "quantities": ["s", "efficiency"] }
```

The client sends the networks evaluated, as the editor has them now, so
edits after the job count. The answer is `[frequency, …]` arrays like
the network request's. Far fields and powers come the same way, from
their own outputs.

### Synthesis

```
POST /api/jobs/{job}/results/{output}/match
{ "port": 0, "source": { "load": true },
  "bands": [ { "start": 865e6, "end": 868e6, "below_db": -15 },
             { "start": 902e6, "end": 928e6, "below_db": -15 } ],
  "max_parts": 3, "parts": ["inductor", "capacitor"],
  "series": "E24", "q": { "inductor": 40, "capacitor": 200 } }
```

1. **Two parts, at one frequency** (CST's template): the eight series
   or shunt L/C topologies have closed forms. At each frequency, two or
   four of them match exactly; the result is each one's values and the
   bandwidth it keeps at the given level. As a result curve this is the
   antenna's bandwidth potential, a good goal for the geometry itself.
2. **Several parts, several bands** (Optenni's approach): enumerate
   ladders of up to `max_parts` series and shunt parts. Start each from
   the two-part solutions, then fit the values to the bands' goals by
   local optimization, since the circuit is cheap (microseconds per
   evaluation). Snap the values to the chosen series and fit again.
   Rank by the worst margin over the bands, then by efficiency with the
   parts' Q, then by part count.

The answer is a ranked list of candidates: topology, values, each band's
worst |S| and efficiency. The GUI saves one as a network.

### Goals and optimization

- A network goal's measure gets `matching: [network ids]`: S, and a new
  `efficiency` part, measured at the sources through those networks.
  Far-field goals get it too (realized gain with the network).
- **Circuit-only points**: a study whose varied parameters are used only
  by networks needs one run of the start point. Every point after that
  is evaluated on that run's stored S in milliseconds. The ask/tell
  study runs unchanged, its points simply finishing at once.
- **Geometry and match together**: an optimization may name networks
  to *refit at each point*. After a point's run, the service synthesizes
  or reoptimizes those networks' values for the goals, and scores the
  point with them. The geometry is then judged by what it can be matched
  to, not by its raw S. This is the nested search CST describes (an
  outer sweep or search of geometry, an inner optimization of the
  match), at no extra field runs.

### Into the model

A network's design assumes ideal parts with no coupling to the antenna.
For a check, **Place in the model** turns the network into lumped
[elements](lumped-elements.md) and a discrete port, at positions the user
gives on the board, so one field run includes the parasitics. Optional,
and after the rest.

### GUI

On the S-parameters result, a **Matching** panel:

- choose the port and source, and add series or shunt parts; a Smith
  chart draws each part's arc from the antenna's impedance at a chosen
  frequency, as ADS's utility does, and the band's trace after the last
  part;
- each value has a slider and a field; the matched S, efficiency and
  realized gain update as it moves, since the job service answers in
  milliseconds;
- **Synthesize** lists candidates; **Save as network** stores one in the
  project;
- the S chart shows the matched curve beside the raw one, and a
  bandwidth potential curve on request.

The project's **Matching networks** section edits them as other entities
are edited, with Copy and Paste as JSON.

## Phases

1. Networks in the project (ideal L, C, R with Q, lines, stubs,
   transformers), evaluation of matched S and efficiency, the GUI panel
   with Smith chart and sliders, goals through networks.
2. Synthesis: two parts and bandwidth potential, then several parts over
   several bands with series values.
3. Circuit-only studies on one run, and refitting networks at each
   geometry point.
4. Matched far fields, realized gain and total efficiency (combine
   results); Touchstone blocks as parts.
5. Place a network in the model.

## Questions

- Networks as project entities (proposed), or only a results-side tool
  whose designs are copied out by hand?
- Should the first phase include vendor parts as Touchstone blocks, or
  only ideal parts with Q?
- For several ports, is one network per port enough at first? Networks
  that couple ports, such as a combiner or a hybrid, would need a
  general n-port.
