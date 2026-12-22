# Magnetized ferrites

A ferrite in a static magnetic field turns the fields that cross it one
way and not the other: circulators, isolators and phase shifters are
made of it. The material is CST's biased ferrite, the Polder tensor of a
saturated ferrite with Gilbert damping, given by frequencies rather than
fields.

## The model

A normal material takes an optional `ferrite`: the bias direction b, the
Larmor frequency f₀ = γμ₀H₀/2π, the magnetization frequency
f_m = γμ₀M_s/2π and the damping α
([the fields](../project/materials.md#ferrite)). `mu_r` stays μ∞, the
permeability along the bias and far above the resonance. The
magnetization m (A/m) that the field h adds to the static moment moves
as the linearized Landau–Lifshitz–Gilbert equation says:

```text
dm/dt = b × (ω₀ m − ω_m h + α dm/dt),   B = μ₀ (μ_r h + m)
```

For time as e^{jωt} this is the Polder tensor: across the bias
μ = μ_r + ω_m Ω / (Ω² − ω²) and μ_xy = jκ with κ = ω ω_m / (Ω² − ω²),
Ω = ω₀ + jωα. Its two circular polarizations about b, e = x ∓ jy, see
μ_r + ω_m / (Ω ∓ ω): the first resonates at ω₀.

**Frequencies, not fields.** f₀ and f_m are what the response depends
on, they need no new unit (the project's frequency unit serves), and
references state them so: Pozar's examples and the validation cases give
f₀ and f_m. The [materials page](../project/materials.md#ferrite) gives
the conversions from oersted and gauss. γ, the Landé factor, is folded
into both.

**What it excludes.** The ferrite's magnetic side is its own: magnetic
dispersion terms, loss tangents and tables, and an anisotropic μ or σ_m
would each need their own coupling across components. `mu_r` must be
constant, since it scales the field's step. σ_m and the electric side
take anything.

**Not modeled.** A partially magnetized ferrite (CST's Green–Sandy
model), a bias that varies in space (from a magnetostatic solve), and
saturation by the RF field. The demagnetizing field is the user's: f₀
is for the field inside.

## In the 3D FDTD

Each H point whose dual cell reaches a ferrite carries one component of
m, along its own axis, and w, the share of the cell the ferrite fills
(sampled 3 × 3 × 3). Its B gains μ₀ w m.

**The other components.** b × v at an H_x point needs v_y and v_z, which
live at other points of the Yee cell. Each is the mean of its four
nearest points, as the nonlinear update takes E_⊥: the H_y points at
(±½, ±½) in x and y around an H_x, and so on. For the scheme to keep the
energy, the coupling must be antisymmetric in the energy's inner
product, Σ V w m·m: point i takes point j with weight
¼ √(V_j w_j / V_i w_i), which is ¼ on a uniform grid and symmetric
weighted by V w on a graded one. Only points in a ferrite take part, so
that h pulls on m exactly as m pulls back on h, and a point at the
ferrite's surface sees fewer neighbors. Across a periodic boundary the
neighbor is the point the ghost copies, so a ferrite that fills a
periodic cell is uniform to its edges.

**Steps.** m steps by the trapezoid rule over the H step, with h at its
old and new values:

```text
Δ = b × A [ dt ω₀ (m + Δ/2) − (dt/2) ω_m (h⁺ + h) + α Δ ]
```

A being the averaging. The fixed loop steps H as if m held still, H*;
the true h⁺ is H* − κ Δ, κ = μ₀ w b_curl / dt with b_curl the loop's
coefficient of the curl at the point, which holds with σ_m and in a
CPML. Putting that in, every Δ depends on its neighbors': the points
solve together by fixed-point iteration from Δ = 0, which contracts by
about dt (ω₀ + ω_m κ) / 2 + α, a few iterations for any ferrite at the
time step a ferrite's ε allows. A step that would contract by more than
0.8 is refused when the run starts.

The trapezoid rule makes the precession unconditionally stable on its
own, so the time step stays the one μ_r and ε_r set.

**Where it runs.** After the general points' step, inside the H update,
so a ferrite runs in the fine box of a subgrid as anywhere else. A
ferrite that touches a material whose permeability is dispersive or
varies in time is refused, since that point's H comes from its own flux.
The GPU solver does not have the capability yet.

**Cells.** The mesher sizes a ferrite's cells by its circular
polarizations' |μ|, damped by at least α = 0.05 for this, so that a band
across ω₀ does not ask for cells without end.

## Checks

- A slab biased along the wave turns it: the co- and cross-polarized
  fields before and after it are the two circular polarizations'
  analytic slabs, for both signs of the bias and with damping.
- A slab biased across the wave: h along the bias sees μ_r, h across it
  the extraordinary permeability (μ² − κ²) / μ, since B along the wave
  stays 0.
- A ferrite cube biased off the axes beside a dipole: stable, and the
  dipole's |S₁₁| stays below 1.
