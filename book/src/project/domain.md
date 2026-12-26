# Domain and boundaries

```
Domain {
    dimension     fixed when the project is created
    background    the material that fills space outside objects
    padding       per face: space added around the objects
    boundaries    per face: the physical condition there
}
```

## Dimension

Chosen when the project is created (`dimension`: `one`, the default, or
`two`) and never changed, because changing it would invalidate the
geometry.

**1D** (`one`):

- Everything lies on the **z axis**. Objects are boxes spanning an interval
  of z.
- The domain has two faces, **z-min** (`z_min`) and **z-max** (`z_max`).
- Fields are **transverse**: E and H point along x or y, and waves travel
  along ±z. A probe of the z component is a `dimension_mismatch` issue.

**2D** (`two`):

- Everything lies in the **x–z plane** and is uniform along y: each object
  is an infinitely long cylinder of its cross-section. Objects take every
  [shape](geometry.md).
- The domain has four faces: `x_min`, `x_max`, `z_min` and `z_max`.
- Quantities that would be infinite along y are per unit length of y
  (power in W/m).
- Lumped elements, discrete ports, voltage and current sources, current
  densities and field sources are not in 2D yet: each is a
  `dimension_mismatch` issue. Plane waves and waveguide ports are.

3D will add the y axis, its faces and its shapes to the same format.

## Axes

Each dimension uses some of the axes x, y and z, and adds to the previous
one, so 1D is the special case of 3D:

| Dimension | Axes | Fields do not vary along | Faces |
|---|---|---|---|
| 1D | z | x, y | `z_min`, `z_max` |
| 2D | x, z | y | adds `x_min`, `x_max` |
| 3D | x, y, z | — | adds `y_min`, `y_max` |

Points, such as a probe's position or a box's corners, give exactly the
project's axes: `{ "z": "20" }` in 1D. A material that uses the variable of
a missing axis (`$x` in 1D) is a `dimension_mismatch` issue, since the
fields cannot vary along it.

## Extent

The computational domain is the enabled objects' bounding box plus the
padding on each face. The model reports it as `extent`, a box in meters
(`{ "min": { "z": 0 }, "max": { "z": 0.07 } }` in 1D), once every object and
padding has a value. A project without enabled objects has no extent: an
`empty_domain` issue.

The GUI's Domain section shows it as a table: per axis the domain's
minimum, maximum and size, and the geometry's span inside it.

Padding is a constant length, not negative. The padding is filled with
the background material (Vacuum unless changed).

A face's padding may be `auto` instead, as every face of a new project's
domain starts, its boundary open: an eighth of the wavelength in
vacuum at the middle of the frequencies of interest, as CST's *open (add
space)* boundary adds. It follows the band as the band changes; 1–10 GHz
pads by 6.81 mm. The domain shows `auto` as the face's expression and the
length it comes to as its value, and saves the face in `auto_padding`.
Typing a length ends it. In the GUI each face has an **Automatic padding**
switch, which turned off keeps the length it came to. An automatic face
pads at least that much: a solver may pad it further where it needs
room, as `fdtd_3d` does for a subgridded model's coarse cells
([subgridding](../solvers/fdtd-3d.md#subgridding)); the model lists the
automatic faces in its domain's `auto_padding`.

Give an open face room this way where something radiates: an absorber
right at the geometry takes in its near field too.

## Boundaries

| Boundary | Physical meaning | In 1D |
|---|---|---|
| `open` | Radiation leaves the domain and nothing comes back | A matched absorber |
| `electric` | A perfect electric conductor: tangential E is zero | Reflection −1 for E |
| `magnetic` | A perfect magnetic conductor: tangential H is zero | Reflection +1 for E |
| `periodic` | The domain repeats: what leaves one face enters the opposite one | The two faces are joined |

New projects have open boundaries on every face. `padding` and
`boundaries` give exactly the dimension's faces: `x_min` and `x_max` in 2D
and not in 1D (400 otherwise).

- Periodic boundaries come in pairs along an axis: one periodic face whose
  opposite face is not periodic is a `boundary_mismatch` issue.
- Waveguide ports and incoming plane waves need an `open` face (see
  [Excitations](excitations.md)). An oblique plane wave does not enter
  through periodic faces: the cell repeats there, as for a grating under
  oblique incidence.
- A symmetry boundary will come with 2D and 3D; in 1D it would be the same
  as an electric or magnetic wall.

## Background

The background material fills the padding and any gap between objects. It
counts as used: it is in the model, and it cannot be deleted. Solvers that
absorb at open faces need a constant, non-dispersive material right at the
face; if an object or a varying background reaches an open face, add
padding.
