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

Chosen when the project is created and never changed, because changing it
would invalidate the geometry. Today only **1D** exists:

- Everything lies on the **z axis**. Objects are intervals along z.
- The domain has two faces, **z-min** (`z_min`) and **z-max** (`z_max`).
- Fields are **transverse**: E and H point along x or y, and waves travel
  along ±z. A probe of the z component is a `dimension_mismatch` issue.

2D and 3D will add faces and shapes.

## Extent

The computational domain is the objects' bounding box plus the padding on
each face. The model reports it as `extent` (in metres) once every object
and padding has a value. A project without objects has no extent: an
`empty_domain` issue.

Padding is a constant length, not negative; new projects have none. The
padding is filled with the background material (Vacuum unless changed).

## Boundaries

| Boundary | Physical meaning | In 1D |
|---|---|---|
| `open` | Radiation leaves the domain and nothing comes back | A matched absorber |
| `electric` | A perfect electric conductor: tangential E is zero | Reflection −1 for E |
| `magnetic` | A perfect magnetic conductor: tangential H is zero | Reflection +1 for E |
| `periodic` | The domain repeats: what leaves one face enters the opposite one | The two faces are joined |

New projects have open boundaries on both faces.

- Periodic boundaries come in pairs: one periodic face whose opposite face is
  not periodic is a `boundary_mismatch` issue.
- Ports and incoming plane waves need an `open` face (see
  [Excitations](excitations.md)).
- A symmetry boundary will come with 2D and 3D; in 1D it would be the same
  as an electric or magnetic wall.

## Background

The background material fills the padding and any gap between objects. It
counts as used: it is in the model, and it cannot be deleted. Solvers that
absorb at open faces need a constant, non-dispersive material right at the
face; if an object or a varying background reaches an open face, add
padding.
