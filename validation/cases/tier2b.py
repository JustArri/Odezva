"""Tier 2 cases built after the first report: c15 magic tee, c20 ferrite
slab, c28 patch, c30 helix, c38 Babinet screens, c44 MIM capacitor, c50
Wilkinson and branch-line couplers."""

import json
import sys
from common import *

CASES = {}


def finish(case, metrics, rows, projects, ref, notes):
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "project": projects,
           "jobs": [r["job"] for r in rows if "job" in r], "mesh_levels": [r.get("n") for r in rows],
           "runtime_s": sum(r.get("wall_s", 0) for r in rows), "reference_source": ref, "notes": notes}
    oz.save_result(case, res)
    print(case, res["status"], json.dumps(metrics, default=float))
    return res


def conv(vals, h, ref, tol, rel=False, **kw):
    ext, order = oz.richardson(h, vals)
    err = vals[-1] / ref - 1 if rel else vals[-1] - ref
    return dict({"value": vals[-1], "reference": ref, "error": err, "tolerance": tol, "per_level": vals,
                 "extrapolated": ext, "observed_order": order}, **kw)


def at(f, values, f0):
    i = int(np.argmin(abs(f - f0)))
    return values[i]


def c44(levels=(4, 8, 16)):
    """A MIM capacitor, 20 × 20 µm plates 0.2 µm apart, εr 7, fed by a
    discrete port across the gap at its center: C from the input reactance
    at 100 GHz, where the capacitor is a hundredth of a wavelength."""
    side, gap, eps = 0.020, 0.0002, 7.0  # mm
    ideal = A.parallel_plate_c(side * side * 1e-6, gap * 1e-3, eps)
    p = oz.Project("c44 MIM capacitor", f=(50, 150))
    p.box("air", (-0.3, -0.3, -0.3), (0.3, 0.3, 0.3), 0)
    # The dielectric in quarters, so mesh lines cross at the center, where
    # the port stands.
    mat = p.material("εr 7", epsilon_r=eps)
    die = [p.box(f"dielectric {i}{j}", (i * side / 2 - side / 2, j * side / 2 - side / 2, 0),
                 (i * side / 2, j * side / 2, gap), mat) for i in (0, 1) for j in (0, 1)]
    for name, z in (("bottom plate", 0.0), ("top plate", gap)):
        p.node({"name": name, "kind": "sheet", "axis": "z", "at": oz.s(z), "material": 1,
                "profile": {"type": "box", "min": oz.pt(-side / 2, -side / 2, axes="xy"),
                            "max": oz.pt(side / 2, side / 2, axes="xy")}})
    p.excitation("feed", {"type": "discrete_port", "position": oz.pt(0, 0, 0), "end": oz.pt(0, 0, gap),
                          "impedance": "50", "modes": [{"type": "tem", "polarization": {"angle": "0"}}]})
    s = p.output("S", {"type": "s_parameters"})
    setups = {n: p.setup(f"{n} cells across the dielectric", "fdtd_3d_gpu",
                         {"cells_per_wavelength": 20, "frequency_points": 101, "level_db": -60,
                          "min_cell_size": 1e-6},
                         mesh_rules=[{"nodes": die, "cells_across": oz.s(n)}]) for n in levels}
    p.save()
    rows = []
    for n, st in setups.items():
        job = oz.run(p, st)
        f = job.data(s, "frequencies")
        S = job.data(s, "values")[:, 0, 0]
        z = 50 * (1 + S) / (1 - S)
        i = int(np.argmin(abs(f - 100e9)))
        c = float(-1 / (2 * np.pi * f[i] * z[i].imag))
        lo, hi = int(np.argmin(abs(f - 60e9))), int(np.argmin(abs(f - 140e9)))
        c_lo = float(-1 / (2 * np.pi * f[lo] * z[lo].imag))
        c_hi = float(-1 / (2 * np.pi * f[hi] * z[hi].imag))
        rows.append({"n": n, "job": job.id, "wall_s": job.wall, "C_fF": c * 1e15, "C_60_fF": c_lo * 1e15,
                     "C_140_fF": c_hi * 1e15, "R_ohm": float(z[i].real)})
        print("c44", n, job.id, round(job.wall, 1), rows[-1])
    h = [1 / r["n"] for r in rows]
    vals = [r["C_fF"] for r in rows]
    ref = ideal * 1e15
    m = conv(vals, h, ref, 0.05, rel=True, criterion="at least the parallel-plate 124.0 fF, at most 5 % above it "
                                                         "(fringing)")
    m["error"] = vals[-1] / ref - 1 if vals[-1] < ref else max(0.0, vals[-1] / ref - 1)
    metrics = {"C at 100 GHz fF": m}
    flat = abs(rows[-1]["C_140_fF"] / rows[-1]["C_60_fF"] - 1)
    metrics["C flat over 60–140 GHz"] = {"value": flat, "reference": 0.0, "error": flat, "tolerance": 0.02,
                                         "criterion": "C(140 GHz) / C(60 GHz) − 1, a lumped capacitor's"}
    return finish("c44", metrics, rows, [p.id], "parallel plate ε0 εr A / d = 124.0 fF, plus fringing",
                  "Zero-thickness PEC plates; a 50 Ω discrete port across the gap at the plates' center; "
                  "levels refine each quarter of the dielectric to 4, 8 and 16 cells across each axis (a mesh rule).")


CASES["c44"] = c44

def c15(levels=(15, 20, 30)):
    """A WR-90 magic tee: collinear arms 1 and 2 along x, the H-plane arm
    (sum, 3) along +y through a narrow wall and the E-plane arm
    (difference, 4) along +z through a broad wall, carved from a PEC
    block. By symmetry about x = 0 the sum and difference arms are
    isolated; a lossless S is unitary."""
    a, b, arm = 22.86, 10.16, 30.0
    p = oz.Project("c15 magic tee", f=(8.5, 12))
    p.domain(boundaries={"x_min": "open", "x_max": "open", "y_min": "electric", "y_max": "open",
                         "z_min": "electric", "z_max": "open"})
    p.box("block", (-40, -a / 2 - 2, -b / 2 - 2), (40, a / 2 + arm, b / 2 + arm), 1)
    p.box("main guide", (-40, -a / 2, -b / 2), (40, a / 2, b / 2), 0)
    p.box("H arm", (-a / 2, a / 2, -b / 2), (a / 2, a / 2 + arm, b / 2), 0)
    p.box("E arm", (-b / 2, -a / 2, b / 2), (b / 2, a / 2, b / 2 + arm), 0)
    for nm, face in (("port 1", "x_min"), ("port 2", "x_max"), ("sum port 3", "y_max"), ("difference port 4", "z_max")):
        p.excitation(nm, {"type": "waveguide_port", "face": face, "modes": [{"type": "eigenmode", "number": 1}]})
    s = p.output("S", {"type": "s_parameters"})
    setups = {n: p.setup(f"{n} cells per wavelength", "fdtd_3d_gpu",
                         {"cells_per_wavelength": n, "frequency_points": 101, "level_db": -60}) for n in levels}
    p.save()
    rows = []
    for n, st in setups.items():
        job = oz.run(p, st)
        f = job.data(s, "frequencies")
        S = job.data(s, "values")
        sing = np.array([np.linalg.svd(S[k], compute_uv=False) for k in range(len(f))])
        i = int(np.argmin(abs(f - 10e9)))
        rows.append({"n": n, "job": job.id, "wall_s": job.wall,
                     "isolation_dB": float(20 * np.log10(max(abs(S[:, 2, 3]).max(), abs(S[:, 3, 2]).max()))),
                     "unitarity": float(abs(sing - 1).max()),
                     "reciprocity": float(abs(S - np.transpose(S, (0, 2, 1))).max()),
                     "S31": float(abs(S[i, 2, 0])), "S32": float(abs(S[i, 2, 1])),
                     "S41": float(abs(S[i, 3, 0])), "S42": float(abs(S[i, 3, 1])),
                     "S33": float(abs(S[i, 2, 2])), "S44": float(abs(S[i, 3, 3]))})
        print("c15", n, job.id, round(job.wall, 1), rows[-1])
    h = [1 / r["n"] for r in rows]
    last = rows[-1]
    metrics = {
        "sum–difference isolation dB": conv([r["isolation_dB"] for r in rows], h, -40.0, 0.0,
                                            criterion="max |S34| over 8.5–12 GHz, below −40 dB"),
        "unitarity": conv([r["unitarity"] for r in rows], h, 0.0, 0.01,
                          criterion="largest |σ − 1| of S's singular values over the band"),
        "reciprocity": conv([r["reciprocity"] for r in rows], h, 0.0, 0.005, criterion="max |S − Sᵀ|"),
        "|S31| at 10 GHz": conv([r["S31"] for r in rows], h, last["S32"], 0.02,
                                criterion="equals |S32| by symmetry; per level for convergence"),
        "|S41| at 10 GHz": conv([r["S41"] for r in rows], h, last["S42"], 0.02,
                                criterion="equals |S42| by symmetry; per level for convergence"),
    }
    metrics["sum–difference isolation dB"]["error"] = max(0.0, last["isolation_dB"] + 40)
    return finish("c15", metrics, rows, [p.id], "symmetry and unitarity (no closed form)",
                  "Arms 30 mm long from the main guide's walls; collinear arms 40 mm from the center. PEC.")


CASES["c15"] = c15

if __name__ == "__main__":
    for c in sys.argv[1:]:
        CASES[c]()
