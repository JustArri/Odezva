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
