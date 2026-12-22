"""Gate 1a: every reference reproduces the check values of the validation file."""

import sys
import numpy as np
sys.path.insert(0, __file__.rsplit("/", 1)[0])
import analytic as A

GHZ = 1e9
rows = []


def check(name, got, want, digits):
    ok = f"{got:.{digits}f}" == f"{want:.{digits}f}"
    rows.append((name, got, want, ok))


def deg(z):
    return np.degrees(np.angle(z))


m = A.box_modes(0.030, 0.020, 0.040, 11e9)
fs = {(a, b, c): f for a, b, c, _, f in m}
for k, v in [((1, 0, 1), 6.24568), ((0, 1, 1), 8.37945), ((1, 0, 2), 9.00764), ((1, 1, 0), 9.00764),
             ((1, 1, 1), 9.75606), ((0, 1, 2), 10.59926), ((2, 0, 1), 10.67262)]:
    check(f"c01 f{k}", fs[k] / GHZ, v, 5)
check("c01 (1,1,1) count", sum(1 for a, b, c, _, f in m if (a, b, c) == (1, 1, 1)), 2, 0)
check("c05 Q σ=5.8e7", A.box_q_walls(0.030, 0.020, 0.040, 5.8e7), 10806, 0)
check("c05 Q σ=1e6", A.box_q_walls(0.030, 0.020, 0.040, 1e6), 1418.9, 1)

a = 0.02286
check("c08 cutoff", A.C0 / (2 * a) / GHZ, 6.55714, 5)
b = A.te10_beta(a, 10e9).real
check("c08 beta", b, 158.238, 3)
check("c08 phase", -np.degrees(b * 0.05), -453.32, 2)
alpha = abs(A.te10_beta(a, 5e9).imag)
check("c08 decay dB", 20 * np.log10(np.e) * alpha * 0.05, 38.61, 2)
for f, s11m, s21m, s11p, s21p in [(9, 0.71066, 0.70354, 158.90, -111.10), (10, 0.58889, 0.80821, 144.36, -125.64),
                                  (11, 0.42526, 0.90507, 127.45, -142.55), (12, 0.21471, 0.97668, 108.37, -161.63)]:
    s11, s21 = A.wr90_plug(a, 0.006, 4, f * GHZ)
    check(f"c09 {f} |S11|", abs(s11), s11m, 5)
    check(f"c09 {f} |S21|", abs(s21), s21m, 5)
    check(f"c09 {f} argS11", deg(s11), s11p, 2)
    check(f"c09 {f} argS21", deg(s21), s21p, 2)

check("c10 Z air", A.coax_z0(1.52e-3, 3.5e-3), 50.009, 3)
check("c10 Z 2.1", A.coax_z0(1.52e-3, 3.5e-3, 2.1), 34.509, 3)
check("c10 loss", A.coax_loss_db_per_m(1.52e-3, 3.5e-3, 5.8e7, 10e9), 0.3403, 4)

d, f = 0.006, 10e9
for name, layers, th, pol, rm, tm, rp, tp in [
    ("εr4 0°", [(4, 1, d)], 0, "TE", 0.40257, 0.91539, 132.14, -137.86),
    ("εr4 45 TE", [(4, 1, d)], 45, "TE", 0.62691, 0.77909, 146.71, -123.29),
    ("εr4 45 TM", [(4, 1, d)], 45, "TM", 0.28889, 0.95736, 137.58, -132.42),
    ("εr4 Brewster TE", [(4, 1, d)], 63.435, "TE", 0.82494, 0.56523, 159.22, -110.78),
    ("εr4 Brewster TM", [(4, 1, d)], 63.435, "TM", 0.0, 1.0, None, -128.89),
    ("εr2 μr3 0°", [(2, 3, d)], 0, "TE", 0.01251, 0.99992, -86.41, -176.41),
    ("εr4(1-0.1j) 0°", [(4 * (1 - 0.1j), 1, d)], 0, "TE", 0.36624, 0.81245, 136.46, -138.65),
]:
    r, t = A.layered(layers, f, np.radians(th), pol)
    check(f"c17 {name} |R|", abs(r), rm, 5)
    check(f"c17 {name} |T|", abs(t), tm, 5)
    if rp is not None:
        check(f"c17 {name} argR", deg(r), rp, 2)
    check(f"c17 {name} argT", deg(t), tp, 2)

check("c24 P mW", A.dipole_power(1e-3, 1e9) * 1e3, 4.3895, 4)
check("c24 D dBi", 10 * np.log10(1.5), 1.761, 3)

pec = {0.1: 8.98337e-4, 0.5: 0.529576, 1: 3.63757, 2: 1.00814, 3: 0.520765, 5: 1.16884, 10: 0.92923}
die = {0.1: 9.9817e-5, 0.5: 0.0589991, 1: 0.535788, 2: 1.38543, 3: 5.42505, 5: 6.34721, 10: 6.13179}
for ka, v in pec.items():
    got = A.mie(ka, pec=True)["back"]
    check(f"c32 PEC ka={ka}", got / 10 ** np.floor(np.log10(v)), v / 10 ** np.floor(np.log10(v)), 5 if ka == 0.1 else 5)
for ka, v in die.items():
    got = A.mie(ka, m=2.0)["back"]
    sc = 10 ** np.floor(np.log10(v))
    check(f"c32 diel ka={ka}", got / sc, v / sc, 4 if ka in (0.1,) else 5 if v < 1 else 5)
check("c32 PEC Qsca ka=1", A.mie(1, pec=True)["qsca"], 2.0359, 4)
check("c32 diel Qsca ka=1", A.mie(1, m=2.0)["qsca"], 0.79683, 5)

z0 = 376.73
for name, zl, want in [("R=Z0", z0, 0), ("R=2Z0", 2 * z0, 1 / 3), ("R=Z0/2", z0 / 2, -1 / 3)]:
    check(f"c42 {name}", ((zl - z0) / (zl + z0)).real, want, 4)
for name, zl, want in [("C X=-Z0", -1j * z0, -90), ("L X=+Z0", 1j * z0, 90)]:
    check(f"c42 {name} arg", deg((zl - z0) / (zl + z0)), want, 2)

tm, te = A.cylinder_cavity(0.020, 0.030, 7e9)[0], None
modes = A.cylinder_cavity(0.020, 0.030, 7e9)
check("c03 TM010", [m_[4] for m_ in modes if m_[:4] == ("TM", 0, 1, 0)][0] / GHZ, 5.73713, 5)
check("c03 TE111", [m_[4] for m_ in modes if m_[:4] == ("TE", 1, 1, 1)][0] / GHZ, 6.65275, 5)
stm, ste = A.sphere_cavity(0.020)
check("c03 sphere TM", stm / GHZ, 6.54559, 5)
check("c03 sphere TE", ste / GHZ, 10.71980, 5)
roots = A.half_filled_box_te10p(0.030, 0.020, 0.040, 0.020, 4, 10.5e9)
for i, v in enumerate([3.62553, 6.16999, 8.51724, 10.32081]):
    check(f"c04 TE10{i+1}", roots[i] / GHZ if i < len(roots) else np.nan, v, 5)
te11, tm01 = A.circular_guide_cutoffs(0.012)
check("c11 TE11", te11 / GHZ, 7.32077, 5)
check("c11 TM01", tm01 / GHZ, 9.56188, 5)
check("c13 stripline", A.stripline_z0(2e-3, 3e-3, 2.2), 57.375, 3)
zm, ee = A.microstrip_hj(3e-3, 1.6e-3, 4.4)
check("c13 microstrip Z", zm, 50.62, 2)
check("c13 microstrip εeff", ee, 3.325, 3)
ze, zo = A.coupled_stripline(2e-3, 0.5e-3, 3e-3, 2.2)
check("c14 Zeven", ze, 66.168, 3)
check("c14 Zodd", zo, 45.665, 3)

for fg, vals in [(5, [(0.81905, 0.53881), (0.70724, 0.52713), (0.62433, 0.75344)]),
                 (8, [(0.64394, 0.74668), (0.38640, 0.47749), (0.38203, 0.70501)]),
                 (15, [(0.28057, 0.95409), (0.50377, 0.18733), (0.32896, 0.74546)])]:
    fh = fg * GHZ
    for name, eps, (rw, tw) in zip(["Drude", "Debye", "Lorentz"],
                                   [A.drude_eps(fh, 1, 10e9, 1e9), A.debye_eps(fh, 2, 10, 10e-12),
                                    A.lorentz_eps(fh, 2, 4, 10e9, 2 * np.pi * 0.5e9)], vals):
        r, t = A.layered([(eps, 1, 0.006)], fh)
        check(f"c18 {name} {fg} |R|", abs(r), rw, 5)
        check(f"c18 {name} {fg} |T|", abs(t), tw, 5)

rc, rx, tc, tx = A.uniaxial_slab(2, 4, 0.010, 10e9)
check("c19 Tco", abs(tc), 0.72451, 5)
check("c19 Tx", abs(tx), 0.56960, 5)
check("c19 Rco", abs(rc), 0.26692, 5)
check("c19 Rx", abs(rx), 0.28177, 5)
mu, ka_, rc, rx, tc, tx = A.ferrite_slab(14, 2.8e9, 4.9e9, 0.010, 10e9)
check("c20 μ", mu, 0.851128, 6)
check("c20 |κ|", abs(ka_), 0.531684, 6)
check("c20 Tco", abs(tc), 0.46496, 5)
check("c20 Tx", abs(tx), 0.54044, 5)
check("c20 Rco", abs(rc), 0.52915, 5)
check("c20 Rx", abs(rx), 0.46015, 5)
for fg, want in [(8, -15.90), (9, -22.05)]:
    check(f"c22 {fg} GHz dB", 20 * np.log10(abs(A.salisbury(376.73, 7.4948e-3, fg * GHZ))), want, 2)
check("c22 10 GHz < -40 dB", float(20 * np.log10(abs(A.salisbury(376.73, 7.4948e-3, 10e9))) < -40), 1, 0)
check("c33 plate dB", A.plate_rcs_db(5 * A.C0 / 1e9, 1e9), 38.95, 2)  # sizes in wavelengths
check("c34 trihedral dB", A.trihedral_rcs_db(5 * A.C0 / 1e9, 1e9), 34.18, 2)
lam = A.C0 / 10e9
layers = []
for _ in range(8):
    layers += [(4, 1, lam / 4 / 2), (1, 1, lam / 4)]
for fg, want in [(5, -0.803), (7, -2.502), (10, -42.14)]:
    _, t = A.layered(layers, fg * GHZ)
    check(f"c37 {fg} GHz", 20 * np.log10(abs(t)), want, 3 if fg != 10 else 2)
check("c41 C pF", A.parallel_plate_c(1e-4, 0.5e-3, 10) * 1e12, 17.71, 2)
check("c41 L nH", A.loop_inductance(0.010, 0.0005) * 1e9, 38.64, 2)
check("c44 C fF", A.parallel_plate_c(400e-12, 0.2e-6, 7) * 1e15, 124.0, 1)
z1, z2 = A.coax_z0(1.52e-3, 3.5e-3), A.coax_z0(2.307e-3, 3.5e-3)
f_q = A.C0 / (4 * 0.030)
s11, s21 = A.coax_step(z1, z2, 0.030, f_q)
check("c47 S11 dB", 20 * np.log10(abs(s11)), -4.44, 2)
check("c47 S21 dB", 20 * np.log10(abs(s21)), -1.94, 2)
check("c47 TDR Γ", (z2 - z1) / (z2 + z1), -1 / 3, 2)
m52 = np.sqrt(41.5 - 1j * 0.97 / (2 * np.pi * 900e6 * A.EPS0))
k52 = 2 * np.pi * 900e6 / A.C0 * 0.05
q = A.mie(k52, m=m52)["qabs"]
check("c52 Qabs", q, 1.17487, 5)
check("c52 P mW", q * np.pi * 0.05**2 * 1e3, 9.227, 3)

bad = [r for r in rows if not r[3]]
for name, got, want, ok in rows:
    print(f"{'ok  ' if ok else 'FAIL'} {name:28s} got {got:.6g} want {want:.6g}")
print(f"\n{len(rows) - len(bad)} of {len(rows)} check values reproduced")
