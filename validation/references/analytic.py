"""Independent analytic references for the validation cases.

Nothing here imports the simulator. SI units, time dependence e^(+jωt),
so lossy media have ε = ε' − jε''.
"""

import numpy as np
from scipy import special, optimize, integrate

C0 = 299_792_458.0
MU0 = 4e-7 * np.pi
EPS0 = 1.0 / (MU0 * C0**2)
ETA0 = 376.7303


# c01, c02, c04, c05: rectangular cavities

def box_modes(a, b, d, fmax):
    """TE/TM modes (m, n, p, kind, f) of a PEC box a × b × d below fmax."""
    out = []
    for m in range(0, 8):
        for n in range(0, 8):
            for p in range(0, 8):
                f = C0 / 2 * np.sqrt((m / a) ** 2 + (n / b) ** 2 + (p / d) ** 2)
                if f == 0 or f > fmax:
                    continue
                # Along z: TE_mnp needs p ≥ 1 and (m, n) ≠ (0, 0); TM_mnp needs m, n ≥ 1.
                if p >= 1 and (m, n) != (0, 0):
                    out.append((m, n, p, "TE", f))
                if m >= 1 and n >= 1:
                    out.append((m, n, p, "TM", f))
    return sorted(out, key=lambda t: t[4])


def box_q_walls(a, b, d, sigma, m=1, n=0, p=1):
    """Q of the TE_10p mode of an a × b × d box (field along y, b the height) with
    walls of conductivity σ (Pozar 6.46)."""
    assert (m, n) == (1, 0)
    k = np.pi * np.sqrt((1 / a) ** 2 + (p / d) ** 2)
    f = k * C0 / (2 * np.pi)
    w = 2 * np.pi * f
    rs = np.sqrt(w * MU0 / (2 * sigma))
    eta = ETA0
    l = p
    num = (k * a * d) ** 3 * b * eta
    den = 2 * np.pi**2 * rs * (2 * l**2 * a**3 * b + 2 * b * d**3 + l**2 * a**3 * d + a * d**3)
    return num / den


def half_filled_box_te10p(a, b, d, h, epsr, fmax):
    """TE_10p-family resonances of the a × b × d box filled with εr for z < h
    (field along y, uniform in y; sin(πx/a) across x)."""
    kx = np.pi / a

    def g(f):
        k0 = 2 * np.pi * f / C0
        b1 = np.sqrt(complex(epsr * k0**2 - kx**2))
        b2 = np.sqrt(complex(k0**2 - kx**2))
        # Ey ~ sin(b1 z) below, sin(b2 (d − z)) above; continuity of Ey and dEy/dz.
        return (b1 * np.cos(b1 * h) * np.sin(b2 * (d - h)) + b2 * np.sin(b1 * h) * np.cos(b2 * (d - h)))

    def real_g(f):
        v = g(f)
        return v.real if abs(v.imag) < 1e-9 * max(1, abs(v.real)) else v.real + v.imag

    fs = np.linspace(1e8, fmax, 200001)
    vals = np.array([real_g(f) for f in fs])
    roots = []
    for i in np.nonzero(np.sign(vals[:-1]) != np.sign(vals[1:]))[0]:
        r = optimize.brentq(real_g, fs[i], fs[i + 1], xtol=1e-6)
        # A root needs a standing wave in the filling: both regions evanescent
        # (sinh profiles) cannot meet the walls' conditions.
        if np.sqrt(epsr) * 2 * np.pi * r / C0 > kx and abs(g(r)) < 1e-3 * (np.pi / a) ** 2 * 10:
            roots.append(r)
    return roots


# c03: cylinder and sphere cavities

def cylinder_cavity(radius, height, fmax):
    modes = []
    for n in range(0, 5):
        for i in range(1, 5):
            pnm = special.jn_zeros(n, i)[-1]
            pnm_p = special.jnp_zeros(n, i)[-1]
            for l in range(0, 5):
                ftm = C0 / (2 * np.pi) * np.sqrt((pnm / radius) ** 2 + (l * np.pi / height) ** 2)
                if ftm <= fmax:
                    modes.append(("TM", n, i, l, ftm))
                if l >= 1:
                    fte = C0 / (2 * np.pi) * np.sqrt((pnm_p / radius) ** 2 + (l * np.pi / height) ** 2)
                    if fte <= fmax:
                        modes.append(("TE", n, i, l, fte))
    return sorted(modes, key=lambda t: t[4])


def sphere_cavity(radius, n=1):
    """Lowest TM_n and TE_n resonances of a PEC sphere: TE from j_n(ka) = 0, TM from
    d/dr[r j_n(kr)] = 0 at r = a."""
    def jn(x):
        return special.spherical_jn(n, x)

    def rjn_p(x):
        return special.spherical_jn(n, x) + x * special.spherical_jn(n, x, derivative=True)

    xs = np.linspace(0.5, 20, 20000)
    te = [optimize.brentq(jn, xs[i], xs[i + 1]) for i in range(len(xs) - 1) if np.sign(jn(xs[i])) != np.sign(jn(xs[i + 1]))]
    tm = [optimize.brentq(rjn_p, xs[i], xs[i + 1]) for i in range(len(xs) - 1) if np.sign(rjn_p(xs[i])) != np.sign(rjn_p(xs[i + 1]))]
    f = lambda x: x * C0 / (2 * np.pi * radius)
    return f(tm[0]), f(te[0])


# c08, c09, c11, c12: waveguides

def te10_beta(a, f, epsr=1.0):
    k = 2 * np.pi * f / C0 * np.sqrt(epsr + 0j)
    return np.sqrt(k**2 - (np.pi / a) ** 2 + 0j)


def wr90_plug(a, length, epsr, f):
    """S11 and S21 of a full-height dielectric plug in a rectangular guide, TE10,
    referred to the plug's faces."""
    b0 = te10_beta(a, f)
    b1 = te10_beta(a, f, epsr)
    # TE wave impedances are ωμ/β; use admittances ∝ β.
    z0, z1 = 1 / b0, 1 / b1
    return slab_from_impedances(z0, z1, b1 * length)


def slab_from_impedances(z0, z1, phase):
    """Reflection and transmission of a layer of impedance z1 and electrical
    length `phase` (β d) between half-spaces of impedance z0."""
    r = (z1 - z0) / (z1 + z0)
    e = np.exp(-1j * phase)
    s11 = r * (1 - e**2) / (1 - r**2 * e**2)
    s21 = (1 - r**2) * e / (1 - r**2 * e**2)
    return s11, s21


def circular_guide_cutoffs(radius):
    te11 = special.jnp_zeros(1, 1)[0] * C0 / (2 * np.pi * radius)
    tm01 = special.jn_zeros(0, 1)[0] * C0 / (2 * np.pi * radius)
    return te11, tm01


# c10, c47: coaxial lines

def coax_z0(a, b, epsr=1.0):
    return ETA0 / (2 * np.pi * np.sqrt(epsr)) * np.log(b / a)


def coax_loss_db_per_m(a, b, sigma, f, epsr=1.0):
    rs = np.sqrt(2 * np.pi * f * MU0 / (2 * sigma))
    z0 = coax_z0(a, b, epsr)
    alpha = rs / (2 * z0) * (1 / a + 1 / b) / (2 * np.pi)
    return 20 * np.log10(np.e) * alpha


def coax_step(z_outer, z_mid, length, f, epsr=1.0):
    """S11, S21 of a line section of impedance z_mid and length between lines of z_outer (TEM)."""
    beta = 2 * np.pi * f / C0 * np.sqrt(epsr)
    return slab_from_impedances(z_outer, z_mid, beta * length)


# c17, c18, c19, c22, c37: plane waves through layers

def layered(layers, f, theta=0.0, pol="TE", eps_out=1.0):
    """R and T of a stack of (eps_r, mu_r, thickness) between half-spaces of eps_out.

    R = E_t,refl / E_t,inc at the front face; T = E_t,trans at the back face
    over E_t,inc at the front face, both tangential E, phase along the normal."""
    k0 = 2 * np.pi * f / C0
    kt = k0 * np.sqrt(eps_out) * np.sin(theta)

    def kz_z(eps, mu):
        kz = np.sqrt(eps * mu * k0**2 - kt**2 + 0j)
        if kz.imag > 0:
            kz = -kz
        w = 2 * np.pi * f
        z = w * mu * MU0 / kz if pol == "TE" else kz / (w * eps * EPS0)
        return kz, z

    _, z_out = kz_z(eps_out, 1.0)
    # ABCD of each layer in (E_t, H_t).
    m = np.eye(2, dtype=complex)
    for eps, mu, d in layers:
        kz, z = kz_z(eps, mu)
        m = m @ np.array([[np.cos(kz * d), 1j * z * np.sin(kz * d)], [1j * np.sin(kz * d) / z, np.cos(kz * d)]])
    a, b, c, d_ = m.ravel()
    den = a + b / z_out + c * z_out + d_
    t = 2 / den
    r = (a + b / z_out - c * z_out - d_) / den
    return r, t


def drude_eps(f, eps_inf, fp, gamma_rad):
    w, wp = 2 * np.pi * f, 2 * np.pi * fp
    return eps_inf - wp**2 / (w**2 - 1j * w * gamma_rad)


def debye_eps(f, eps_inf, eps_s, tau):
    w = 2 * np.pi * f
    return eps_inf + (eps_s - eps_inf) / (1 + 1j * w * tau)


def lorentz_eps(f, eps_inf, eps_s, f0, delta_rad):
    w, w0 = 2 * np.pi * f, 2 * np.pi * f0
    return eps_inf + (eps_s - eps_inf) * w0**2 / (w0**2 - w**2 + 2j * w * delta_rad)


def uniaxial_slab(eps_o, eps_e, d, f, angle_deg=45.0):
    """Co- and cross-polarized R and T of a slab whose optical axis lies in its
    plane at `angle_deg` to the incident E."""
    re, te = layered([(eps_e, 1, d)], f)
    ro, to = layered([(eps_o, 1, d)], f)
    c, s = np.cos(np.radians(angle_deg)), np.sin(np.radians(angle_deg))
    t_co = te * c**2 + to * s**2
    t_x = (te - to) * c * s
    r_co = re * c**2 + ro * s**2
    r_x = (re - ro) * c * s
    return r_co, r_x, t_co, t_x


def ferrite_slab(eps, f0, fm, d, f, mu_inf=1.0):
    """Normal incidence on a ferrite slab biased along the normal: circular
    eigenwaves with μ± = μ ± κ (Polder, e^{jωt})."""
    w0, wm, w = 2 * np.pi * f0, 2 * np.pi * fm, 2 * np.pi * f
    mu = mu_inf + w0 * wm / (w0**2 - w**2)
    kappa = w * wm / (w0**2 - w**2)
    rp, tp = layered([(eps, mu + kappa, d)], f)
    rm, tm = layered([(eps, mu - kappa, d)], f)
    # Linear x input = (RHC + LHC)/2: co = (a + b)/2, cross = (a − b)/(2j).
    t_co, t_x = (tp + tm) / 2, (tp - tm) / 2j
    r_co, r_x = (rp + rm) / 2, (rp - rm) / 2j
    return mu, kappa, r_co, r_x, t_co, t_x


def salisbury(rs, d, f):
    """Reflection of a resistive sheet rs (Ω/sq) a distance d in front of a PEC."""
    k0 = 2 * np.pi * f / C0
    zl = 1j * ETA0 * np.tan(k0 * d)
    zin = 1 / (1 / rs + 1 / zl)
    return (zin - ETA0) / (zin + ETA0)


# c24, c25: short current element

def dipole_power(il, f):
    k = 2 * np.pi * f / C0
    return ETA0 * (k * il) ** 2 / (12 * np.pi)


# c32, c52: Mie series

def mie(ka, m=None, pec=False, terms=None):
    """Backscatter σ/(πa²), scattering, extinction and absorption efficiencies
    of a sphere of relative index m (complex, e^{jωt} so loss has Im m < 0) or PEC."""
    x = float(ka)
    nmax = terms or int(x + 4 * x ** (1 / 3) + 10)
    n = np.arange(1, nmax + 1)
    jx = special.spherical_jn(n, x)
    jxp = special.spherical_jn(n, x, derivative=True)
    yx = special.spherical_yn(n, x)
    yxp = special.spherical_yn(n, x, derivative=True)
    hx = jx + 1j * yx
    hxp = jxp + 1j * yxp
    psi, psip = x * jx, jx + x * jxp
    xi, xip = x * hx, hx + x * hxp
    if pec:
        an = psip / xip
        bn = psi / xi
    else:
        mc = np.conj(m)  # Bohren–Huffman use e^{−iωt}: m = n + iκ
        mx = mc * x
        jm = special_spherical_jn_complex(n, mx)
        jmp = special_spherical_jn_complex(n, mx, derivative=True)
        psim, psimp = mx * jm, jm + mx * jmp
        an = (mc * psim * psip - psi * psimp) / (mc * psim * xip - xi * psimp)
        bn = (psim * psip - mc * psi * psimp) / (psim * xip - mc * xi * psimp)
    qsca = 2 / x**2 * np.sum((2 * n + 1) * (abs(an) ** 2 + abs(bn) ** 2))
    qext = 2 / x**2 * np.sum((2 * n + 1) * (an + bn).real)
    back = abs(np.sum((2 * n + 1) * (-1) ** n * (an - bn))) ** 2 / x**2
    return {"back": back, "qsca": qsca, "qext": qext, "qabs": qext - qsca, "an": an, "bn": bn}


def special_spherical_jn_complex(n, z, derivative=False):
    """Spherical Bessel j_n of a complex argument by downward recurrence."""
    n = np.asarray(n)
    nmax = int(n.max())
    start = nmax + int(abs(z)) + 30
    vals = np.zeros(start + 2, dtype=complex)
    vals[start + 1], vals[start] = 0, 1e-30
    for k in range(start, 0, -1):
        vals[k - 1] = (2 * k + 1) / z * vals[k] - vals[k + 1]
    j0 = np.sin(z) / z
    vals = vals * (j0 / vals[0])
    if not derivative:
        return vals[n]
    # j_n' = j_{n-1} − (n+1)/z j_n
    return vals[n - 1] - (n + 1) / z * vals[n]


def mie_bistatic(ka, theta, m=None, pec=False):
    """Bistatic σ/(πa²) in the E-plane and H-plane at scattering angles θ (rad)."""
    res = mie(ka, m=m, pec=pec)
    an, bn = res["an"], res["bn"]
    nmax = len(an)
    n = np.arange(1, nmax + 1)
    out_e, out_h = [], []
    for th in np.atleast_1d(theta):
        mu = np.cos(th)
        pi = np.zeros(nmax + 1)
        tau = np.zeros(nmax + 1)
        pi[1] = 1.0
        if nmax >= 2:
            pi[2] = 3 * mu
        for k in range(3, nmax + 1):
            pi[k] = (2 * k - 1) / (k - 1) * mu * pi[k - 1] - k / (k - 1) * pi[k - 2]
        for k in range(1, nmax + 1):
            tau[k] = k * mu * pi[k] - (k + 1) * pi[k - 1]
        cf = (2 * n + 1) / (n * (n + 1))
        s1 = np.sum(cf * (an * pi[1:] + bn * tau[1:]))
        s2 = np.sum(cf * (an * tau[1:] + bn * pi[1:]))
        out_e.append(4 * abs(s2) ** 2 / ka**2)
        out_h.append(4 * abs(s1) ** 2 / ka**2)
    return np.array(out_e), np.array(out_h)


# c13, c14: strip lines

def stripline_z0(w, b, epsr):
    """Zero-thickness centered stripline, exact (conformal mapping)."""
    k = 1 / np.cosh(np.pi * w / (2 * b))
    kp = np.tanh(np.pi * w / (2 * b))
    return ETA0 / (4 * np.sqrt(epsr)) * special.ellipk(k**2) / special.ellipk(kp**2)


def coupled_stripline(w, s, b, epsr):
    """Even and odd impedances of edge-coupled zero-thickness striplines (Cohn)."""
    ke = np.tanh(np.pi * w / (2 * b)) * np.tanh(np.pi * (w + s) / (2 * b))
    ko = np.tanh(np.pi * w / (2 * b)) / np.tanh(np.pi * (w + s) / (2 * b))
    z = lambda k: ETA0 / (4 * np.sqrt(epsr)) * special.ellipk(1 - k**2) / special.ellipk(k**2)
    return z(ke), z(ko)


def microstrip_hj(w, h, epsr):
    """Hammerstad–Jensen quasi-static Z0 and εeff of a zero-thickness microstrip."""
    u = w / h
    a = 1 + np.log((u**4 + (u / 52) ** 2) / (u**4 + 0.432)) / 49 + np.log(1 + (u / 18.1) ** 3) / 18.7
    bb = 0.564 * ((epsr - 0.9) / (epsr + 3)) ** 0.053
    eeff = (epsr + 1) / 2 + (epsr - 1) / 2 * (1 + 10 / u) ** (-a * bb)
    fu = 6 + (2 * np.pi - 6) * np.exp(-((30.666 / u) ** 0.7528))
    z01 = ETA0 / (2 * np.pi) * np.log(fu / u + np.sqrt(1 + (2 / u) ** 2))
    return z01 / np.sqrt(eeff), eeff


# c33, c34: physical optics

def patch_resonance(L, W, h, epsr):
    """A rectangular patch's resonance by the transmission-line model:
    ε_eff of the patch as a microstrip, each radiating edge extended by
    Hammerstad's ΔL; for thin substrates (Balanis, Antenna Theory)."""
    e = (epsr + 1) / 2 + (epsr - 1) / 2 / np.sqrt(1 + 12 * h / W)
    dl = 0.412 * h * (e + 0.3) * (W / h + 0.264) / ((e - 0.258) * (W / h + 0.8))
    return C0 / (2 * (L + 2 * dl) * np.sqrt(e))


def patch_cavity_resonance(L, W, h, epsr):
    """The TM10 resonance by the cavity model: the ideal cavity's
    c/(2L√εr), lowered by the edges' fringing capacitance against the
    parallel plate's, each weighted by the mode's field there (cos²(πx/L):
    ½ over the plate and along the non-radiating edges, 1 at the radiating
    ones), the plate's inductance unchanged; the dynamic capacitance of
    Wolff and Knoppik, without effective dimensions, so the fringe is
    counted once. A fringe per unit length is half what a microstrip of
    that width holds past its parallel plate, by Hammerstad and Jensen."""
    def fringe(w, er):
        z, e = microstrip_hj(w, h, er)
        return (np.sqrt(e) / (C0 * z) - EPS0 * er * w / h) / 2

    plate = EPS0 * epsr * L * W / h / 2
    dynamic = plate + 2 * W * fringe(L, epsr) + L * fringe(W, epsr)
    return C0 / (2 * L * np.sqrt(epsr)) * np.sqrt(plate / dynamic)


def patch_length(f, W, h, epsr):
    """The length for a resonance at f by the same model."""
    e = (epsr + 1) / 2 + (epsr - 1) / 2 / np.sqrt(1 + 12 * h / W)
    dl = 0.412 * h * (e + 0.3) * (W / h + 0.264) / ((e - 0.258) * (W / h + 0.8))
    return C0 / (2 * f * np.sqrt(e)) - 2 * dl


def plate_rcs_db(side, f):
    """Broadside RCS of a square plate, dB relative to λ²."""
    lam = C0 / f
    return 10 * np.log10(4 * np.pi * side**4 / lam**2 / lam**2)


def trihedral_rcs_db(edge, f):
    """Peak RCS of a triangular trihedral, dB relative to λ²."""
    lam = C0 / f
    return 10 * np.log10(4 * np.pi * edge**4 / (3 * lam**2) / lam**2)


# c41, c44: static values

def parallel_plate_c(area, gap, epsr):
    return EPS0 * epsr * area / gap


def loop_inductance(R, r):
    return MU0 * R * (np.log(8 * R / r) - 2)
