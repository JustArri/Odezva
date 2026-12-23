"""c12 an H-plane step and an inductive iris in WR-90, c16 a 3-pole iris
filter, against mode matching (references/mode_matching.py)."""

import sys
from common import *
import mode_matching as MM
from guides import A_WR, B_WR, add_ports, run_levels, summarize
from slab1d import metric, wrap, deg

LEVELS = [15, 30, 60]
MODES = 120
# The filter's irises (aperture, thickness, the cavity after it), mm, tuned
# by mode matching for 9.8–10.2 GHz.
FILTER = [(12.86, 2.0, 14.87), (9.15, 2.0, 16.75), (9.15, 2.0, 14.87), (12.86, 2.0, 0.0)]
LEAD = 10.0


def guide(name, length, f):
    p = oz.Project(name, f=f)
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    p.box("guide", (0, 0, 0), (A_WR, B_WR, length), 0)
    return p


def iris(p, name, d, z0, t):
    side = (A_WR - d) / 2
    p.box(f"{name} left", (0, 0, z0), (side, B_WR, z0 + t), 1)
    p.box(f"{name} right", (A_WR - side, 0, z0), (A_WR, B_WR, z0 + t), 1)


def compare(metrics, levels, h, freqs, reference, label):
    f = levels[0]["f"]
    for fg in freqs:
        i = int(np.argmin(abs(f - fg * 1e9)))
        ref = reference(f[i])
        for nm, ij in (("S11", (0, 0)), ("S21", (1, 0))):
            v = [complex(lv["S"][i, ij[0], ij[1]]) for lv in levels]
            r = complex(ref[ij])
            metrics[f"{label} {fg:g} GHz |{nm}|"] = limit(metric(abs(v[-1]), abs(r), 0.01,
                                                                per_level=[abs(x) for x in v], h=h))
            metrics[f"{label} {fg:g} GHz arg{nm}"] = limit(metric(deg(v[-1]), deg(r), 1.0, "deg",
                                                                [deg(x) for x in v], h), wrap)


def limit(m, diff=lambda d: d):
    """Judged by the Richardson limit: the irises' edges converge at first
    order, as c13's strips do. Without one (levels not monotone) by the
    finest."""
    ext, order = oz.richardson(HS, m["per_level"])
    m.update(finest=m["value"], finest_error=m["error"], extrapolated=ext, observed_order=order)
    if np.isfinite(ext):
        m.update(value=ext, error=float(diff(ext - m["reference"])), criterion="the Richardson limit of the three levels")
    else:
        m["criterion"] = "the finest level, the levels not monotone (converged)"
    return m


HS = [1 / n for n in LEVELS]


def c12():
    metrics, all_levels = {}, []
    # An asymmetric step, 22.86 → 17 mm, one wall straight on.
    a2, zs, length = 17.0, 25.0, 50.0
    p = guide("c12 H-plane step 22.86 to 17 mm", length, (9.5, 12.4))
    p.box("step", (a2, 0, zs), (A_WR, B_WR, length), 1)
    add_ports(p, ref1=zs, ref2=length - zs)
    s = p.output("S", {"type": "s_parameters"})
    levels = run_levels(p, {"f": (s, "frequencies"), "S": (s, "values")}, levels=LEVELS)
    h = [1 / lv["n"] for lv in levels]
    compare(metrics, levels, h, (10, 11, 12),
            lambda f: MM.h_plane_step(A_WR * 1e-3, a2 * 1e-3, 0.0, f, n=MODES), "step")
    all_levels += levels
    # A centered iris 10 mm wide and 2 mm thick.
    d, t, zi, length = 10.0, 2.0, 24.0, 50.0
    q = guide("c12 inductive iris 10 mm, 2 mm thick", length, (8.2, 12.4))
    iris(q, "iris", d, zi, t)
    add_ports(q, ref1=zi, ref2=length - zi - t)
    s = q.output("S", {"type": "s_parameters"})
    levels = run_levels(q, {"f": (s, "frequencies"), "S": (s, "values")}, levels=LEVELS)
    compare(metrics, levels, h, (9, 10, 11, 12),
            lambda f: MM.irises(A_WR * 1e-3, [(d * 1e-3, t * 1e-3, 0.0)], f, n=MODES), "iris")
    all_levels += levels
    return summarize("c12", metrics, all_levels, q,
                     f"mode matching, TE_m0 modes, {MODES} in WR-90 and in proportion in the narrower guides "
                     "(references/mode_matching.py)",
                     notes="The checklist names the step and the iris only; the step (22.86 to 17 mm, one wall "
                     "straight on, 9.5–12.4 GHz) and the iris (10 mm centered, 2 mm thick) were chosen here. S "
                     "refers to the discontinuities' faces. The levels list the step's runs, then the iris's. Projects: "
                     + p.id + ", " + q.id)


def band(f, s21_db, level=-3.0):
    """The edges where |S21| crosses `level` dB around its passband."""
    inside = np.where(s21_db >= level)[0]
    lo, hi = inside[0], inside[-1]
    flo = np.interp(level, [s21_db[lo - 1], s21_db[lo]], [f[lo - 1], f[lo]])
    fhi = np.interp(level, [s21_db[hi + 1], s21_db[hi]], [f[hi + 1], f[hi]])
    return flo, fhi


def c16():
    length = LEAD + sum(t + after for _, t, after in FILTER) + LEAD
    p = guide("c16 3-pole iris filter", length, (9.0, 11.0))
    z = LEAD
    for k, (d, t, after) in enumerate(FILTER):
        iris(p, f"iris {k + 1}", d, z, t)
        z += t + after
    add_ports(p, ref1=LEAD, ref2=LEAD)
    s = p.output("S", {"type": "s_parameters"})
    levels = run_levels(p, {"f": (s, "frequencies"), "S": (s, "values")}, levels=LEVELS, points=801)
    h = [1 / lv["n"] for lv in levels]
    f = levels[0]["f"]
    ref = [MM.irises(A_WR * 1e-3, [(d * 1e-3, t * 1e-3, a * 1e-3) for d, t, a in FILTER], fk, n=MODES)
           for fk in f]
    ref21 = 20 * np.log10(np.abs([r[1, 0] for r in ref]))
    rlo, rhi = band(f, ref21)
    centers, widths = [], []
    for lv in levels:
        lo, hi = band(f, 20 * np.log10(np.abs(lv["S"][:, 1, 0])))
        centers.append((lo + hi) / 2 / 1e9)
        widths.append((hi - lo) / 1e9)
    metrics = {"3 dB center GHz": metric(centers[-1], (rlo + rhi) / 2 / 1e9, 0.003 * 10, per_level=centers, h=h),
               "3 dB width GHz": metric(widths[-1], (rhi - rlo) / 1e9, 0.03 * (rhi - rlo) / 1e9,
                                        per_level=widths, h=h)}
    skirts = {}
    for fg in (9.6, 9.8, 10.0, 10.2, 10.4):
        i = int(np.argmin(abs(f - fg * 1e9)))
        v = [abs(lv["S"][i, 1, 0]) for lv in levels]
        m = metric(v[-1], abs(ref[i][1, 0]), 0.02, per_level=v, h=h)
        if 9.8 <= fg <= 10.2:
            metrics[f"{fg:g} GHz |S21|"] = m
        else:
            # On a skirt |S21| at one frequency repeats the center's shift,
            # steeply: reported, not judged.
            skirts[f"{fg:g} GHz |S21|"] = m
    return summarize("c16", metrics, levels, p, extra={"skirts": skirts}, ref_source=
                     f"mode matching of the same irises, {MODES} TE_m0 modes (references/mode_matching.py)",
                     notes="Four centered irises 2 mm thick, apertures 12.86, 9.15, 9.15, 12.86 mm, cavities "
                     "14.87, 16.75, 14.87 mm, tuned by mode matching for a Chebyshev-like passband over "
                     "9.8–10.2 GHz (return loss below 27 dB there). The center within 0.3 %, the 3 dB width "
                     "within 3 %, |S21| within 0.02 over 9.8–10.2 GHz, at the finest level; |S21| on the skirts (9.6, "
                     "10.4 GHz) reported.")


CASES = {"c12": c12, "c16": c16}

if __name__ == "__main__":
    for c in sys.argv[1:]:
        CASES[c]()
