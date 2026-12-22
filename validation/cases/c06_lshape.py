"""c06: the L-shaped prism of three 20 mm squares, E along the prism
(uniform along it), in the 2D FDTD: a 40 × 40 mm square with a PEC square
filling its top-right quarter, electric walls around. The re-entrant
corner's field is singular, so a reduced convergence order is expected
(about 4/3 for the eigenvalue)."""

import json
import os
from common import *

LEVELS = [float(x) for x in os.environ.get("LEVELS", "1,0.5,0.25,0.125").split(",")]
REF = 7.40701e9  # the file's value


def main():
    p = oz.Project("c06 L-shaped prism", dimension="two", f=(6, 9))
    p.domain(boundaries="electric", padding=0)
    p.box("air", (0, 0), (40, 40), 0)
    p.box("PEC quarter", (20, 20), (40, 40), 1)
    exc = {}
    for h in LEVELS:
        exc[h] = p.excitation(f"J h{h}", {"type": "current_source", "position": oz.pt(13, 31, axes="xz"),
                                          "polarization": {"angle": "0"}, "pitch": "1", "current": "1"})
    out = p.output("Ey", {"type": "field_probe", "field": "e", "component": "y",
                          "position": oz.pt(31, 7, axes="xz")})
    lam = A.C0 / 9e9 * 1e3
    setups = {}
    for h in LEVELS:
        others = [e for k, e in exc.items() if k != h]
        setups[h] = p.setup(f"h = {h} mm", "fdtd_2d",
                            {"cells_per_wavelength": lam / h * 0.9995, "stop": ("choice", "duration"),
                             "duration": 30, "frequency_points": 501},
                            disabled={"excitations": others})
    p.save()
    rows = []
    for h in LEVELS:
        job = oz.run(p, setups[h])
        r = job.resonances(out, dataset=f"e{exc[h]}m0.values", band_start=6e9, band_end=9e9)
        f = min((x["frequency"] for x in r["resonances"]), key=lambda v: abs(v - REF))
        rows.append({"h_mm": h, "job": job.id, "wall_s": job.wall, "f": f,
                     "all": [x["frequency"] for x in r["resonances"]]})
        print("c06", h, job.id, round(job.wall, 1), f)
    hs = [r["h_mm"] for r in rows]
    vals = [r["f"] / 1e9 for r in rows]
    ext, order = oz.richardson(hs[-3:], vals[-3:])
    m = {"value": vals[-1], "reference": REF / 1e9, "error": vals[-1] / (REF / 1e9) - 1, "tolerance": 0.005,
         "per_level": vals, "extrapolated": ext, "observed_order": order,
         "error_order": oz.observed_order(hs[-3:], [v / (REF / 1e9) - 1 for v in vals[-3:]])}
    res = {"status": "PASS" if abs(m["error"]) <= m["tolerance"] else "FAIL", "metrics": {"first mode GHz": m},
           "levels": rows, "project": p.id, "jobs": [r["job"] for r in rows], "mesh_levels": LEVELS,
           "runtime_s": sum(r["wall_s"] for r in rows), "reference_source": "the file's value, 7.40701 GHz",
           "notes": "2D FDTD (fdtd_2d), E along y; order from the three finest levels."}
    oz.save_result("c06", res)
    print("c06", res["status"], json.dumps(m, default=float))


if __name__ == "__main__":
    main()
