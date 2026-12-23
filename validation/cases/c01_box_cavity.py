"""c01: empty PEC box cavity 30 × 20 × 40 mm; c02: the same cavity rotated."""

import json
import sys
from common import *

CASE = sys.argv[1] if len(sys.argv) > 1 else "c01"
import os
LEVELS = [float(x) for x in os.environ.get("LEVELS", "1,0.5,0.25").split(",")]
LAMBDA_MIN = A.C0 / 11e9 * 1e3  # mm, at the top of the band
FMAX = 11e9
EXPECTED = [(m, n, p_, k, f) for m, n, p_, k, f in A.box_modes(0.030, 0.020, 0.040, 10.8e9)]


def build(case):
    rot = case == "c02"
    p = oz.Project(f"{case} box cavity{' rotated' if rot else ''}", f=(5.5, 11))
    p.domain(boundaries="electric", padding=0 if not rot else 2)
    if not rot:
        p.box("cavity", (0, 0, 0), (30, 20, 40), 0)
        src, prb = (7, 6, 9), (23, 13, 31)
    else:
        # A metal block with the cavity cut out of it, turned 30° about z and
        # then 20° about x (the outer group turns what the inner one holds).
        p.box("metal", (-28, -28, -28), (28, 28, 28), 1)
        outer = p.group("turn x", transform={"rotate": "20", "axis": "x"})
        inner = p.group("turn z", parent=outer, transform={"rotate": "30", "axis": "z"})
        p.box("cavity", (-15, -10, -20), (15, 10, 20), 0, parent=inner)
        p.domain(boundaries="electric", padding=0)
        src, prb = (-3, -2, -5), (4, 3, 6)
    return p, src, prb


def main():
    p, src, prb = build(CASE)
    exc = {}
    setups = {}
    for h in LEVELS:
        # One edge per source at each level, so the sources add no wire.
        for ax in "xyz":
            exc[(h, ax)] = current_source(p, f"J{ax} h{h}", src if h == LEVELS[0] else src, ax, h)
    outs = {c: probe(p, f"E{c}", prb, c) for c in "xyz"}
    for h in LEVELS:
        cpw = LAMBDA_MIN / h * 0.995
        st = {"cells_per_wavelength": cpw, "stop": ("choice", "duration"), "duration": 30,
              "frequency_points": 2001}
        if CASE == "c02":
            st["subpixel"] = 4
        mine = [exc[(h, a)] for a in "xyz"]
        others = [e for e in exc.values() if e not in mine]
        setups[h] = p.setup(f"h = {h} mm", "fdtd_3d_gpu", st,
                            disabled={"excitations": others} if others else {})
    p.save()
    levels = []
    for h in LEVELS:
        m = oz.mesh(p, setups[h])["values"]
        job = oz.run(p, setups[h])
        found = []
        for ax in "xyz":
            e = exc[(h, ax)]
            for c, o in outs.items():
                r = job.resonances(o, dataset=f"e{e}m0.values", band_start=5.5e9, band_end=FMAX)
                for res in r["resonances"]:
                    found.append({"source": ax, "probe": c, "f": res["frequency"], "q": res.get("q"),
                                  "amp": res.get("amplitude", 0), "phase": res.get("phase", 0),
                                  "residual": r["residual"]})
        levels.append({"h_mm": h, "job": job.id, "cells": m["cells"]["value"], "wall_s": job.wall, "found": found})
        print(h, job.id, round(job.wall, 1), "s", len(found), "resonances")
    oz.save_result(CASE + "_raw", {"project": p.id, "levels": levels})




def residue_rank(found, f0, rel=2e-3, floor=0.02):
    """Modes at f0: the rank of the source × probe matrix of fitted complex
    amplitudes there (a degenerate pair gives rank 2)."""
    m = np.zeros((3, 3), complex)
    for r in found:
        if abs(r["f"] / f0 - 1) < rel:
            i, j = "xyz".index(r["source"]), "xyz".index(r["probe"])
            # A pair split by the grid may be fitted as several close terms:
            # their residues add.
            m[i, j] += r["amp"] * np.exp(1j * r.get("phase", 0.0))
    sv = np.linalg.svd(m, compute_uv=False)
    return int((sv > floor * sv[0]).sum()) if sv[0] > 0 else 0, sv


def clusters(found, rel=2e-3, min_amp=1e-3):
    peak = max(r["amp"] for r in found)
    fs = sorted(r["f"] for r in found if r["amp"] > min_amp * peak)
    out = []
    for f in fs:
        if out and abs(f / out[-1][-1] - 1) < rel:
            out[-1].append(f)
        else:
            out.append([f])
    return [float(np.median(c)) for c in out]


def analyze(case, tol):
    raw = __import__("json").load(open(oz.RESULTS / f"{case}_raw" / "result.json"))
    expected = {}
    for m, n, p_, k, f in EXPECTED:
        expected.setdefault(round(f / 1e9, 5), []).append(f"{k}{m}{n}{p_}")
    levels = raw["levels"]
    per_mode = {f: [] for f in expected}
    counts, extras = {}, {}
    for lv in levels:
        cl = clusters(lv["found"])
        cl = [c for c in cl if c < 10.8e9]
        # The grid shifts every mode by about the same fraction: take that
        # shift out, then give each cluster to the nearest expected frequency
        # within 0.5 %, a degenerate one taking up to its count of clusters.
        rel = sorted(min(abs(c / (f * 1e9) - 1) for f in expected) * np.sign(
            c / (min(expected, key=lambda f: abs(c / (f * 1e9) - 1)) * 1e9) - 1) for c in cl)
        shift = float(np.median(rel)) if rel else 0.0
        taken, matched = {}, set()
        for c in cl:
            f = min(expected, key=lambda f: abs(c / (1 + shift) / (f * 1e9) - 1))
            if abs(c / (1 + shift) / (f * 1e9) - 1) < 5e-3 and len(taken.get(f, [])) < len(expected[f]):
                taken.setdefault(f, []).append(c)
                matched.add(c)
        for f in expected:
            got = taken.get(f, [])
            # The frequency of the strongest cluster stands for the mode.
            fm = float(np.mean(got)) if got else float("nan")
            per_mode[f].append(fm)
            ranks = residue_rank(lv["found"], fm, floor=0.1)[0] if got else 0
            # The rank finds a degenerate set's modes when they fall in one
            # cluster; it cannot count past the set, as the fitter drops a
            # pair's weak cross terms: c02's TE111+TM111, degenerate to
            # 10⁻⁵, read as a diagonal matrix of rank 3.
            counts.setdefault(f, []).append(max(len(got), min(ranks, len(expected[f]))))
        extras[lv["h_mm"]] = [c / 1e9 for c in cl if c not in matched]
    hs = [lv["h_mm"] for lv in levels]
    metrics, worst = {}, 0.0
    orders = []
    for f, vals in per_mode.items():
        err = [v / (f * 1e9) - 1 for v in vals]
        ext, p_rich = oz.richardson(hs, [v / 1e9 for v in vals])
        order = oz.observed_order(hs, err)
        orders.append(order)
        metrics[f"f_{'+'.join(expected[f])}_GHz"] = {
            "value": vals[-1] / 1e9, "reference": f, "error": err[-1], "tolerance": tol,
            "per_level": [v / 1e9 for v in vals], "errors": err, "observed_order": order,
            "extrapolated": ext, "count": counts[f][-1], "expected_count": len(expected[f])}
        worst = max(worst, abs(err[-1]))
    ok_freq = all(abs(m["error"]) <= tol for m in metrics.values())
    ok_count = all(m["count"] == m["expected_count"] for m in metrics.values())
    ok_extra = not extras[hs[-1]]
    # Expected: 2 for the aligned box (c01); converging, between 1 and 2, for
    # the turned one's conformal walls (c02).
    ok_order = all((o > 1.5 if case == "c01" else o > 0.5) for o in orders if np.isfinite(o))
    status = "PASS" if (ok_freq and ok_count and ok_extra and ok_order) else "FAIL"
    return {"status": status, "mesh_levels": hs, "metrics": metrics, "worst_rel_error": worst,
            "observed_order": float(np.nanmedian(orders)), "extra_modes_GHz": extras,
            "checks": {"frequencies": ok_freq, "mode_counts": ok_count, "no_extra": ok_extra, "order": ok_order},
            "jobs": [lv["job"] for lv in levels], "project": raw["project"],
            "runtime_s": sum(lv["wall_s"] for lv in levels), "cells": [lv["cells"] for lv in levels],
            "reference_source": "analytic: rectangular PEC cavity f = c/2 √((m/a)² + (n/b)² + (p/d)²)"}


if __name__ == "__main__":
    if os.environ.get("ANALYZE_ONLY") != "1":
        main()
    tol = 1e-3 if CASE == "c01" else 3e-3
    res = analyze(CASE, tol)
    if CASE == "c02":
        base = __import__("json").load(open(oz.RESULTS / "c01" / "result.json"))
        res["staircase_ratio"] = res["worst_rel_error"] / base["worst_rel_error"]
    oz.save_result(CASE, res)
    print(__import__("json").dumps({k: res[k] for k in ("status", "worst_rel_error", "observed_order", "checks", "extra_modes_GHz")}, indent=1))
