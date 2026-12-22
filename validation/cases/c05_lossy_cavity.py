"""c05: the c01 cavity with walls of finite conductivity, Q of mode (1,0,1).

The walls are six lossy-metal slabs 2 mm thick around the air, not a block
with the cavity cut out of it: surfaces cut into a conductor lose their
surface impedance (see the validation page's open issues)."""

import json
import os
from common import *

LEVELS = [float(x) for x in os.environ.get("LEVELS", "1,0.5,0.25").split(",")]
SIGMAS = [float(x) for x in os.environ.get("SIGMAS", "1e6,5.8e7").split(",")]
A_, B_, D_ = 30.0, 20.0, 40.0
T = 2.0
LAMBDA_MIN = A.C0 / 7e9 * 1e3


def build(sigma):
    p = oz.Project(f"c05 lossy cavity σ={sigma:g}", f=(5.5, 7))
    p.domain(boundaries="electric", padding=0)
    wall = p.material("walls", type="lossy_metal", sigma=sigma, mu_r=1)
    p.box("cavity", (0, 0, 0), (A_, B_, D_), 0)
    lo, hi = (-T, -T, -T), (A_ + T, B_ + T, D_ + T)
    for ax in range(3):
        for side in (0, 1):
            a, b = list(lo), list(hi)
            if side == 0:
                b[ax] = 0
            else:
                a[ax] = (A_, B_, D_)[ax]
            p.box(f"wall {'xyz'[ax]}{'-+'[side]}", tuple(a), tuple(b), wall)
    return p


def run(sigma):
    p = build(sigma)
    exc, setups = {}, {}
    for h in LEVELS:
        exc[h] = current_source(p, f"Jy h{h}", (10, 10, 13), "y", h)
    out = probe(p, "Ey", (19, 7, 27), "y")
    for h in LEVELS:
        others = [e for k, e in exc.items() if k != h]
        setups[h] = p.setup(f"h = {h} mm", "fdtd_3d_gpu",
                            {"cells_per_wavelength": LAMBDA_MIN / h * 0.9995, "stop": ("choice", "duration"),
                             "duration": 40, "frequency_points": 1001},
                            disabled={"excitations": others} if others else {})
    p.save()
    f_ref = A.C0 / 2 * np.sqrt((1 / (A_ * 1e-3)) ** 2 + (1 / (D_ * 1e-3)) ** 2)
    q_ref = A.box_q_walls(A_ * 1e-3, B_ * 1e-3, D_ * 1e-3, sigma)
    rows = []
    for h in LEVELS:
        m = oz.mesh(p, setups[h])["values"]
        job = oz.run(p, setups[h])
        r = job.resonances(out, dataset=f"e{exc[h]}m0.values", band_start=5.5e9, band_end=7e9)
        res = min(r["resonances"], key=lambda x: abs(x["frequency"] - f_ref))
        rows.append({"h_mm": h, "job": job.id, "cells": m["cells"]["value"], "wall_s": job.wall,
                     "f": res["frequency"], "q": res.get("q"), "residual": r["residual"],
                     "all": [(x["frequency"], x.get("q")) for x in r["resonances"]]})
        print(sigma, h, job.id, round(job.wall, 1), res["frequency"], res.get("q"), r["residual"])
    qs = [r["q"] for r in rows]
    hs = [r["h_mm"] for r in rows]
    ext, order = oz.richardson(hs, qs)
    m = {"value": qs[-1], "reference": q_ref, "error": qs[-1] / q_ref - 1, "tolerance": 0.03, "kind": "relative",
         "per_level": qs, "extrapolated": ext, "observed_order": order,
         "error_order": oz.observed_order(hs, [q / q_ref - 1 for q in qs])}
    mf = {"value": rows[-1]["f"] / 1e9, "reference": f_ref / 1e9, "error": rows[-1]["f"] / f_ref - 1,
          "tolerance": 1.0, "criterion": "reported only (PEC f101; walls shift it by about −f/2Q)"}
    return p, rows, {f"Q σ={sigma:g}": m, f"f101 σ={sigma:g} GHz": mf}


def main():
    metrics, levels, projects, wall = {}, {}, [], 0.0
    for sigma in SIGMAS:
        p, rows, m = run(sigma)
        metrics.update(m)
        levels[f"{sigma:g}"] = rows
        projects.append(p.id)
        wall += sum(r["wall_s"] for r in rows)
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": levels, "project": projects,
           "jobs": [r["job"] for rows in levels.values() for r in rows], "mesh_levels": LEVELS,
           "runtime_s": wall, "reference_source": "Pozar (6.46), references/analytic.py box_q_walls",
           "notes": "Walls as lossy-metal slabs; Q from the resonance fit of one Ey probe."}
    oz.save_result("c05", res)
    print("c05", res["status"], json.dumps(metrics, default=float))


if __name__ == "__main__":
    main()
