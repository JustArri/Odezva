"""Shooting and bouncing rays with physical optics, for PEC plates.

Rays on a square grid start on a plane before the target, each with the
plane wave's field and phase, and are traced through every bounce off the
plates. At each hit the field arriving there, as a ray tube of the grid's
cross-section dA, induces the physical-optics current ηJ = 2 n̂ × (k̂ × E)
over the tube's footprint dA/|n̂·k̂|, which radiates to the observation
direction; the bounce's reflection E′ = 2(n̂·E)n̂ − E goes on. Summed over
every hit this is single, double and higher bounces' PO, the fringe
currents of the plates' edges left out:

    σ = k²/(4π) |Σ (ηJ)⊥ e^{jφ} e^{jk ŝ·r} dS|²   for |E_incident| = 1.
"""

import numpy as np

C0 = 299_792_458.0


def triangle_xyz(a):
    """A triangular trihedral of edge a: three right triangles in the
    coordinate planes, legs along the axes. Each plate as (normal axis,
    test of its in-plane coordinates)."""
    return [(axis, lambda u, v, a=a: (u >= 0) & (v >= 0) & (u + v <= a)) for axis in range(3)]


def square_xyz(a):
    return [(axis, lambda u, v, a=a: (u >= 0) & (v >= 0) & (u <= a) & (v <= a)) for axis in range(3)]


def backscatter(plates, f, incidence, polarization, extent, rays_per_wavelength=40, bounces=6):
    """σ (m²) for a plane wave travelling along `incidence` with E along
    `polarization`, observed back along −incidence. `plates` lie in the
    coordinate planes through the origin, lit from their positive side;
    `extent` bounds the target (m)."""
    lam = C0 / f
    k = 2 * np.pi / lam
    ki = np.asarray(incidence, float)
    ki /= np.linalg.norm(ki)
    e0 = np.asarray(polarization, float)
    e0 -= e0.dot(ki) * ki
    e0 /= np.linalg.norm(e0)
    ks = -ki
    # The launch plane, through a point well before the target.
    u = np.cross(ki, [0.0, 0.0, 1.0] if abs(ki[2]) < 0.9 else [1.0, 0.0, 0.0])
    u /= np.linalg.norm(u)
    v = np.cross(ki, u)
    d = lam / rays_per_wavelength
    span = np.arange(-extent, extent + d / 2, d)
    gu, gv = np.meshgrid(span, span)
    centre = np.full(3, extent / 2) - 3 * extent * ki
    r = centre + gu.reshape(-1, 1) * u + gv.reshape(-1, 1) * v
    n = len(r)
    kdir = np.tile(ki, (n, 1))
    e = np.tile(e0, (n, 1)).astype(complex)
    phase = -k * (r @ ki)
    alive = np.ones(n, bool)
    total = np.zeros(3, complex)
    da = d * d
    for _ in range(bounces):
        # The nearest plate each live ray meets ahead of it.
        best_t = np.full(n, np.inf)
        best_axis = np.full(n, -1)
        for axis, inside in plates:
            kk = kdir[:, axis]
            with np.errstate(divide="ignore", invalid="ignore"):
                t = -r[:, axis] / kk
            hit = alive & (kk < 0) & (t > 1e-12)
            p = r + np.where(hit, t, 0.0)[:, None] * kdir
            others = [a for a in range(3) if a != axis]
            hit &= inside(p[:, others[0]], p[:, others[1]])
            closer = hit & (t < best_t)
            best_t[closer], best_axis[closer] = t[closer], axis
        live = best_axis >= 0
        if not live.any():
            break
        idx = np.where(live)[0]
        t = best_t[idx]
        r[idx] += t[:, None] * kdir[idx]
        phase[idx] -= k * t
        normal = np.zeros((len(idx), 3))
        normal[np.arange(len(idx)), best_axis[idx]] = 1.0
        kin, ein = kdir[idx], e[idx]
        cos = np.abs(np.einsum("ij,ij->i", normal, kin))
        ej = 2 * np.cross(normal, np.cross(kin, ein))
        ej -= np.outer(ej @ ks, ks)
        w = np.exp(1j * (phase[idx] + k * (r[idx] @ ks))) * da / cos
        total += (ej * w[:, None]).sum(axis=0)
        e[idx] = 2 * np.einsum("ij,ij->i", normal, ein)[:, None] * normal - ein
        kdir[idx] = kin - 2 * np.einsum("ij,ij->i", normal, kin)[:, None] * normal
        alive = live
    return k * k / (4 * np.pi) * np.vdot(total, total).real


def trihedral_axis_db(edge, f, rays_per_wavelength=40, polarization=(1.0, -1.0, 0.0)):
    """A triangular trihedral's backscatter on its symmetry axis, dB re λ²."""
    lam = C0 / f
    s = backscatter(triangle_xyz(edge), f, (-1, -1, -1), polarization, edge * 1.1, rays_per_wavelength)
    return 10 * np.log10(s / lam**2)
