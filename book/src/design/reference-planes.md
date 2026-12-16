# Reference planes

A waveguide port measures its waves at the domain face. The S-parameters
are often wanted somewhere else: at the edge of a device a line feeds,
with the line between taken out, or further out, at a connector the
domain leaves out. A **reference plane** moves them there.

## What other tools do

- **CST** (waveguide port, "Distance to ref. plane"): a distance per port,
  positive outward and negative inward, applied after the run; the same
  "Deembed S-Parameter" post-processing changes it later without solving
  again. Only waveguide ports take one.
- **HFSS**: a de-embedding distance per wave port, positive into the
  model.
- **openEMS**: a measurement plane shift per port, in the port's own
  coordinates; the voltage and current are taken at that plane.
- **Meep** leaves it to the user's scripts.

## The project

```
waveguide_port { face, modes, reference_impedance?, reference_plane? }
```

`reference_plane` is a length in the project's unit, absent meaning the
face itself. As in CST, **positive is outward**, as if the port's line
went on past the face, and negative is into the domain. It applies to every
mode of the port. Discrete ports have none: they sit on the element, with
no line on either side to move along.

## The math

Along the port's line the power waves referred to its own wave impedance η
only turn in phase. With τ = d / v, the distance over the phase speed of
the medium at the face (its constant ε and μ, as the port's η is), an
incident wave at the plane leads the one at the face and an outgoing one
lags it:

a' = a e<sup>j2πfτ</sup>, b' = b e<sup>−j2πfτ</sup>,
S'<sub>ij</sub> = S<sub>ij</sub> e<sup>−j2πf(τ<sub>i</sub>+τ<sub>j</sub>)</sup>.

The shift is applied in η's basis, before the S-parameters are referred to
`reference_impedance`, since only along the line itself is the shift a
pure phase. Everything built from the port waves follows:

- **S-matrix**: as above. Its `reference_phases` (rad, per frequency and
  terminal) say how far each port's waves were moved: 2πfτ for a TEM
  line, β(f)·d for a 2D port's mode, so both dimensions answer alike.
- **Conversion matrices**: the outgoing wave at its own frequency f + n·f_m,
  the incident one at f.
- **Joint runs**: the F-parameters a and b at the planes, and the active
  S-parameters and impedances from them. A combination shifts its drives
  the same way, so it still equals the joint run.
- **Unchanged**: the port signals diagnostic and the energy balance, which
  describe the port as it is.

## Where we differ

- The plane is **part of the port**, so a job's results already hold it;
  moving it means running again. A later "move the planes" step can do it
  on a finished job, as combining does, since it needs only the S-matrix
  and its delays.
- The line is taken lossless, as the port's impedance is. A lossy or
  dispersive medium at the face would need its complex propagation
  constant at each frequency.

## Tests

A 20 mm slab with 40 mm and 30 mm of vacuum to its ports, with the planes
moved in by 30 and 20 mm, has the S-matrix of the same slab with 10 mm on
either side, to 4·10⁻⁴ at 60 cells per wavelength. Moving the short one's
planes out gives the long one back. Every |Sᵢⱼ| stays as it was. A joint run
and a combination with one port's plane moved in still agree.

## Later

- Moving the planes of a finished job, without solving again.
- Lossy and dispersive port media.
