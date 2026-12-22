"""Gate 1b: the tests can fail. c17's normal-incidence slab (1D FDTD) with
a deliberate error in its input, checked against the unchanged reference
by the same comparison as c17: εr off by 5 %, thickness off by 2 %, S11's
sign flipped, and the lossy slab's conductivity doubled."""

import json
from common import *
from slab1d import layers_project, run_levels, slab_metrics

D = 6.0
SIGMA = 2 * np.pi * 10e9 * A.EPS0 * 0.4  # εr = 4(1 − 0.1j) at 10 GHz


def check(name, mat, d, ref_eps, flip=False):
    p, s_out = layers_project(f"gate 1b {name}", [(mat, d)], (8, 12))
    levels = run_levels(p, s_out, 401, levels=[160])
    if flip:
        for lv in levels:
            lv["S"] = lv["S"].copy()
            lv["S"][:, 0, 0] *= -1
    r, t = A.layered([(ref_eps, 1, D * 1e-3)], 10e9)
    m = slab_metrics(levels, [(10e9, r, t, "")])
    failed = [k for k, v in m.items() if abs(v["error"]) > v["tolerance"]]
    print(name, "fails" if failed else "PASSES (bad)", failed)
    return {"error": name, "project": p.id, "job": levels[0]["job"], "failed_metrics": failed,
            "metrics": {k: {"value": v["value"], "reference": v["reference"], "error": v["error"],
                            "tolerance": v["tolerance"]} for k, v in m.items()},
            "detected": bool(failed)}


def main():
    rows = [
        check("εr 4 → 4.2 (+5 %)", dict(epsilon_r=4.2), D, 4),
        check("thickness 6 → 6.12 mm (+2 %)", dict(epsilon_r=4), D * 1.02, 4),
        check("S11 sign flipped", dict(epsilon_r=4), D, 4, flip=True),
        check("σ doubled", dict(epsilon_r=4, sigma=2 * SIGMA), D, 4 - 0.4j),
    ]
    res = {"status": "PASS" if all(r["detected"] for r in rows) else "FAIL", "checks": rows,
           "notes": "Each perturbed run must fail c17's tolerances (|R|, |T| 0.01; phases 2°)."}
    oz.save_result("gate1b", res)
    print("gate1b", res["status"])


if __name__ == "__main__":
    main()
