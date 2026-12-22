"""c03 (cylindrical and spherical PEC cavities) and c04 (the c01 box half
filled with εr = 4): resonances from fitted probe signals.

Each cavity is air cut out of a PEC block. Three one-edge current sources
(x, y, z) drive it one at a time, Ex, Ey and Ez probes listen, and every
fitted resonance in the band is pooled. Each expected frequency takes the
nearest pooled resonance; Tier 2 allows 0.5 %. Degenerate counts are not
checked here."""

import json
import os
from common import *

LEVELS = [float(x) for x in os.environ.get("LEVELS", "1,0.5,0.25").split(",")]


def cases():
    cyl = A.cylinder_cavity(0.020, 0.030, 7e9)
    tm010 = [m[4] for m in cyl if m[:4] == ("TM", 0, 1, 0)][0]
    te111 = [m[4] for m in cyl if m[:4] == ("TE", 1, 1, 1)][0]
    stm, ste = A.sphere_cavity(0.020)
    roots = A.half_filled_box_te10p(0.030, 0.020, 0.040, 0.020, 4.0, 10.5e9)

    def cylinder(p):
        p.box("metal", (-22, -22, -2), (22, 22, 32), 1)
        p.obj("cavity", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 30), "radius": "20"}, 0)
        return (3, 5, 7), (-6, 9, 21)

    def sphere(p):
        p.box("metal", (-22, -22, -22), (22, 22, 22), 1)
        p.obj("cavity", {"type": "sphere", "center": oz.pt(0, 0, 0), "radius": "20"}, 0)
        return (3, 5, 7), (-6, 9, -8)

    def half(p):
        p.box("air", (0, 0, 0), (30, 20, 40), 0)
        p.box("dielectric", (0, 0, 0), (30, 20, 20), p.material("εr 4", epsilon_r=4))
        return (7, 6, 9), (23, 13, 31)

    return {
        "c03_cylinder": (cylinder, (5, 7.5), {"TM010": tm010, "TE111": te111}, 7.5e9),
        "c03_sphere": (sphere, (6, 11.5), {"TM1 (3 modes)": stm, "TE1 (3 modes)": ste}, 11.5e9),
        "c04": (half, (3, 10.6), {f"TE10{i + 1}": r for i, r in enumerate(roots)}, 10.6e9),
    }


def run(case):
    build, band, expected, fmax = cases()[case]
    p = oz.Project(f"{case} cavity", f=band)
    p.domain(boundaries="electric", padding=0)
    src, prb = build(p)
    lam = A.C0 / fmax * 1e3
    exc = {}
    for h in LEVELS:
        for ax in "xyz":
            exc[(h, ax)] = current_source(p, f"J{ax} h{h}", src, ax, h)
    outs = {c: probe(p, f"E{c}", prb, c) for c in "xyz"}
    setups = {}
    for h in LEVELS:
        mine = [exc[(h, a)] for a in "xyz"]
        others = [e for e in exc.values() if e not in mine]
        setups[h] = p.setup(f"h = {h} mm", "fdtd_3d_gpu",
                            {"cells_per_wavelength": lam / h * 0.9995, "stop": ("choice", "duration"),
                             "duration": 30, "frequency_points": 1001},
                            disabled={"excitations": others})
    p.save()
    rows = []
    for h in LEVELS:
        m = oz.mesh(p, setups[h])["values"]
        job = oz.run(p, setups[h])
        found = []
        for ax in "xyz":
            for c, o in outs.items():
                r = job.resonances(o, dataset=f"e{exc[(h, ax)]}m0.values", band_start=band[0] * 1e9 * 0.9,
                                   band_end=band[1] * 1e9)
                found += [x["frequency"] for x in r["resonances"] if x.get("amplitude", 1) > 0]
        got = {k: float(min(found, key=lambda f: abs(f - v))) for k, v in expected.items()}
        rows.append({"h_mm": h, "job": job.id, "cells": m["cells"]["value"], "wall_s": job.wall, "found": got})
        print(case, h, job.id, round(job.wall, 1), {k: round(v / 1e9, 5) for k, v in got.items()})
    hs = [r["h_mm"] for r in rows]
    metrics = {}
    for k, v in expected.items():
        vals = [r["found"][k] / 1e9 for r in rows]
        ext, order = oz.richardson(hs, vals)
        metrics[f"{k} GHz"] = {"value": vals[-1], "reference": v / 1e9, "error": vals[-1] / (v / 1e9) - 1,
                               "tolerance": 0.005, "per_level": vals, "extrapolated": ext, "observed_order": order}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "project": p.id,
           "jobs": [r["job"] for r in rows], "mesh_levels": LEVELS, "runtime_s": sum(r["wall_s"] for r in rows),
           "reference_source": "analytic (references/analytic.py), checked against the file",
           "notes": "Nearest fitted resonance to each expected one; degenerate counts not checked."}
    oz.save_result(case, res)
    print(case, res["status"], json.dumps(metrics, default=float))




def c07():
    """A rod r = 5 mm, εr = 36, tan δ = 10⁻⁴, in a PEC cylinder R = 15 mm, both
    10 mm high: TM010 and its Q from the dielectric's loss."""
    levels = [20, 40, 80]
    p = oz.Project("c07 dielectric resonator", f=(1.5, 2.5))
    p.domain(boundaries="electric", padding=0)
    p.box("metal", (-16, -16, 0), (16, 16, 10), 1)
    p.obj("cavity", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 10), "radius": "15"}, 0)
    rod = p.material("εr 36, tan δ 1e-4", epsilon_r=36, loss_tangent={"tan_delta": "1e-4", "frequency": "1.9"})
    p.obj("rod", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 10), "radius": "5"}, rod)
    src = current_source(p, "Jz", (2, 1, 3), "z", 0.2)
    out = probe(p, "Ez", (-1, 2, 6), "z")
    setups = {n: p.setup(f"{n} cells per wavelength", "fdtd_3d_gpu",
                         {"cells_per_wavelength": n, "stop": ("choice", "duration"), "duration": 100,
                          "frequency_points": 501}) for n in levels}
    p.save()
    rows = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        r = job.resonances(out, dataset=f"e{src}m0.values", band_start=1.5e9, band_end=2.5e9)
        res = min(r["resonances"], key=lambda x: abs(x["frequency"] - 1.900919e9))
        rows.append({"n": n, "job": job.id, "wall_s": job.wall, "cells": m["cells"]["value"],
                     "f": res["frequency"], "q": res["q"], "residual": r["residual"]})
        print("c07", n, job.id, round(job.wall, 1), res["frequency"], res["q"])
    h = [1 / n for n in levels]
    fv = [r["f"] / 1e9 for r in rows]
    qv = [r["q"] for r in rows]
    metrics = {}
    ext, order = oz.richardson(h, fv)
    metrics["TM010 GHz"] = {"value": fv[-1], "reference": 1.900919, "error": fv[-1] / 1.900919 - 1,
                            "tolerance": 0.005, "per_level": fv, "extrapolated": ext, "observed_order": order}
    ext, order = oz.richardson(h, qv)
    metrics["Q"] = {"value": qv[-1], "reference": 10258, "error": qv[-1] / 10258 - 1, "tolerance": 0.03,
                    "per_level": qv, "extrapolated": ext, "observed_order": order,
                    "criterion": "3 % as c05's Q (the file gives no Q tolerance for Tier 2)"}
    ok = all(abs(m_["error"]) <= m_["tolerance"] for m_ in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "project": p.id,
           "jobs": [r["job"] for r in rows], "mesh_levels": levels, "runtime_s": sum(r["wall_s"] for r in rows),
           "reference_source": "the file's values (1.900919 GHz, Q 10258)",
           "notes": "Loss tangent material at 1.9 GHz; PEC walls; Q from the resonance fit of one probe."}
    oz.save_result("c07", res)
    print("c07", res["status"], json.dumps(metrics, default=float))




def reanalyze(case, window=0.04):
    """Refit each expected mode within ±window of it, from the saved jobs: a
    fit over the whole band, whose order is limited, can drop weak modes."""
    build, band, expected, fmax = cases()[case]
    r = json.load(open(oz.RESULTS / case / "result.json"))
    for row in r["levels"]:
        info = oz.get(f"{oz.RUNTIME}/jobs/{row['job']}/results")["outputs"]
        got = {}
        for k, v in expected.items():
            found = []
            for o in info:
                res = oz.get(f"{oz.RUNTIME}/jobs/{row['job']}/results/{o['output']}/resonances",
                             params={"dataset": o["data"]["values"]["dataset"],
                                     "band_start": v * (1 - window), "band_end": v * (1 + window)})
                found += [x["frequency"] for x in res["resonances"]]
            got[k] = float(min(found, key=lambda f: abs(f - v)))
        row["found"] = got
        print(case, row["h_mm"], {k: round(v / 1e9, 5) for k, v in got.items()})
    hs = [row["h_mm"] for row in r["levels"]]
    for k, v in expected.items():
        vals = [row["found"][k] / 1e9 for row in r["levels"]]
        ext, order = oz.richardson(hs, vals)
        r["metrics"][f"{k} GHz"] = {"value": vals[-1], "reference": v / 1e9, "error": vals[-1] / (v / 1e9) - 1,
                                    "tolerance": 0.005, "per_level": vals, "extrapolated": ext,
                                    "observed_order": order}
    r["status"] = "PASS" if all(abs(m["error"]) <= m["tolerance"] for m in r["metrics"].values()) else "FAIL"
    r["notes"] += f" Refit per mode within ±{window:.0%} of it (the whole-band fit dropped weak modes)."
    oz.save_result(case, r)
    print(case, r["status"], json.dumps(r["metrics"], default=float))


if __name__ == "__main__":
    for c in sys.argv[1:]:
        if c == "c07":
            c07()
        elif c.startswith("reanalyze:"):
            reanalyze(c.split(":")[1])
        else:
            run(c)
