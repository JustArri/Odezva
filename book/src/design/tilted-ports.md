# Waveguide ports for tilted lines

Status: built on 2026-12-19.

A waveguide port lies on a face of the domain, as the grid needs, and
until now its line had to cross the face straight on. A trace turned on
a board, a coaxial feed entering at a slant or a horn's throat cut at an
angle meets the face obliquely. CST asks for ports on planes along the
axes and for lines that cross them square; this port keeps the plane
along the axes and takes the line at an angle.

## The port

```json
{ "type": "waveguide_port", "face": "x_min",
  "region": { "min": { "y": "-6", "z": "0" }, "max": { "y": "6", "z": "4" } },
  "direction": { "x": "1", "y": "0.5", "z": "0" },
  "modes": [ { "type": "eigenmode", "number": 1 } ] }
```

- `direction`: optional, a vector along the line, any length; absent,
  the face's normal. Its sign does not matter: the port takes the way
  into the domain. 3D only.
- It may lean any way off the normal, up to 60°; more is refused with
  the reason, as the line's cross-section, which the face cuts stretched
  by 1/cos θ, would be too coarse to solve.
- The line must run straight through the port's few cells next to the
  face, as a straight port's must not change there.
- `region`, `modes`, `reference_plane` and line impedances work as on a
  straight port. The reference plane is measured along the line.

## The mode

The mode of a tilted line is the mode of its own cross-section, the
plane across `direction`, carried along it:
E(r) = e(r⊥) e^{−jβ d̂·r}. The port solves it on a grid of its own
(`tilt.rs`) laid on that cross-section, through the middle of the
port's rectangle on its measuring plane, at the smallest cell size in
the rectangle. Its axes are a, across the face's normal and the line,
and b = d̂ × a. Its materials are what the main grid has where each
point's line, carried along d̂, crosses the measuring plane; points
whose line misses the port's rectangle are walls. An E edge is held
only where both its nodes are in a conductor: a held edge beside a free
node leaves that node's charge out, and a coaxial line has no TEM mode.
The solver is the straight port's (`modes.rs`), on that grid.

From the cross-section's tangential E and K E come the whole mode: the
longitudinal E from Gauss's law and the longitudinal H from Faraday's,
both a quarter period out of step. On the face each tangential E and H
takes the mode's field at its point, read off the cross-section along
d̂ by bilinear interpolation, with the phase of its way along d̂ from
the middle.

The cross-section's axis b flips between ports on opposite faces, so
the solver's sign would differ between them; a tilted mode is signed by
its field instead: the larger mean along a face tangent is positive,
when it is clear of the noise; else its field pointing out from its
power's centroid; else its peak along a face tangent.

## Launching

A straight port reads its 1D line at each point's distance along the
normal. A tilted one reads it at the distance along d̂, as an oblique
plane wave already does, so the wave enters at the line's angle; the
quarter-period parts read it a quarter wavelength of the mode frequency
further. The 1D line runs at the mode's phase velocity, with its
spacing the projection of the face's cells on d̂, so, as on a straight
port, the launch is exact at the mode frequency and close around it.

## Measuring

The overlaps are the reciprocity integrals over the measuring plane,
the incoming and outgoing waves

a = ½∫[E × (h − j h_d) + (e − j e_d) × H]·n̂ e^{jβτ},
b = ½∫[E × (h + j h_d) − (e + j e_d) × H]·n̂ e^{−jβτ},

τ each point's way along d̂ from the plane's middle, the mode normalized
to unit power through the face as the face's own sums give it. The
weights are complex and change with frequency through β, so each basis
frequency carries four real overlaps per step, a's and b's in step and
out of it, and the Lagrange interpolation between basis frequencies
interpolates the weights exactly. The wave each step records going out
is the in-step part less the quarter-period part a quarter period of
the mode frequency earlier.

## The PML

Beyond the face the PML extends the face's materials outward. For a
tilted port they go on along d̂, as the line does, so the line does not
end in a step at the face: the line drifts sideways in the PML as it
goes. Where it would leave the port's rectangle within the PML's first
three quarters, the run is refused and told how much room it needs:
past that the PML has taken out what a cut reflects.

## Not in this step

- Tilted ports in 2D, and on the GPU's reduction (the GPU still gathers
  the planes and the CPU reduces them, as for straight ports).
- Voltage paths and current loops on tilted ports.
- Lines that bend or change within the port's cells.

## Accuracy

The staircased walls of a slanted line set its width to a part of a
cell, and the two ports' cross-sections see it each at their own
offset. At 40 cells per wavelength:

| Line at 30° | \|S11\| | \|\|S21\| − 1\| | S21's phase |
|---|---|---|---|
| Coaxial, 2–6 GHz, subpixel 4 | ≤ 0.056 | ≤ 0.021 | ≤ 0.065 rad |
| Rectangular, TE10, 9–12 GHz | ≤ 0.10, at cutoff's side | ≤ 0.002 | ≤ 0.13 rad |

The same guide leaning 10° reflects ≤ 0.024, at 1° ≤ 0.06: the error
follows how the walls fall on the cells, not the angle. Sampling the
cross-section conformally, by the share of each edge open, did not
help.

## Tests

- A rectangular guide and a coaxial line crossing the domain at 30°
  between two tilted ports: |S11| small and |S21| near 1, its phase
  β along the line's length. Straight ports on the slanted coax are
  refused.
- A port whose direction is its normal: the straight port's results.
- Refusals: 2D, a zero vector, more than 60°.
