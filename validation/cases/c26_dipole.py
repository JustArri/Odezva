"""c26: a center-fed thin-wire dipole, 142 mm long, radius 0.5 mm.

A PEC thin wire along z with a 50 Ω discrete port across its middle 2 mm.
The resonance is where the input reactance crosses zero; directivity and
gains come from far fields at 0.97, 1.00 and 1.03 GHz, interpolated to it."""

import json
import os
from common import *

LEVELS = [float(x) for x in os.environ.get("LEVELS", "20,40,80").split(",")]
FF = [0.97, 1.0, 1.03]
Z0 = 50.0


MONO = os.environ.get("CASE", "c26") == "c27"


def build():
    if MONO:
        # c27: the upper half on an electric wall at z = 0, fed across its
        # lowest 1 mm: the image of c26's 2 mm gap.
        p = oz.Project("c27 monopole on infinite PEC", f=(0.7, 1.3))
        p.domain(boundaries={"z_min": "electric"}, padding=0)
        p.box("air", (-100, -100, 0), (100, 100, 150), 0)
        path, feed = [oz.pt(0, 0, 0), oz.pt(0, 0, 71)], (oz.pt(0, 0, 0), oz.pt(0, 0, 1))
    else:
        p = oz.Project("c26 center-fed wire dipole", f=(0.7, 1.3))
        p.box("air", (-100, -100, -150), (100, 100, 150), 0)
        path, feed = [oz.pt(0, 0, -71), oz.pt(0, 0, 71)], (oz.pt(0, 0, -1), oz.pt(0, 0, 1))
    p.node({"name": "wire", "kind": "wire", "material": 1, "radius": "0.5", "path": path})
    port = p.excitation("feed", {"type": "discrete_port", "position": feed[0], "end": feed[1],
                                 "impedance": oz.s(Z0),
                                 "modes": [{"type": "tem", "polarization": {"angle": "0"}}]})
    s = p.output("S", {"type": "s_parameters"})
    ffs = [p.output(f"far field {f} GHz", {"type": "far_field", "frequency": oz.s(f)}) for f in FF]
    return p, port, s, ffs


def resonance(f, z):
    x = z.imag
    k = next((k for k in range(1, len(f)) if x[k - 1] < 0 <= x[k]), None)
    if k is None:
        return float("nan"), float("nan"), None
    t = x[k - 1] / (x[k - 1] - x[k])
    return f[k - 1] + t * (f[k] - f[k - 1]), z.real[k - 1] + t * (z.real[k] - z.real[k - 1]), k


def main():
    p, port, s, ffs = build()
    setups = {n: p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu",
                         {"cells_per_wavelength": n, "frequency_points": 601, "stop": ("choice", "energy_decay"),
                          "level_db": -50}) for n in LEVELS}
    p.save()
    rows = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        info = job.results()["outputs"]
        f = job.data(s, "frequencies")
        S = job.data(s, "values")[:, 0, 0]
        z = Z0 * (1 + S) / (1 - S)
        f_res, r_res, k = resonance(f, z)
        z_at = {}
        if MONO:
            dip = {r["n"]: r for r in json.load(open(oz.RESULTS / "c26" / "result.json"))["levels"]}
            fd = dip[n]["f_res"]
            z_at = {"f_dipole": fd, "Z_at_dipole_resonance": [float(np.interp(fd, f, z.real)),
                                                              float(np.interp(fd, f, z.imag))]}
        if not np.isfinite(f_res):
            f_res = z_at.get("f_dipole", 1e9)
        s_res = np.interp(f_res, f, S.real) + 1j * np.interp(f_res, f, S.imag)
        mismatch = 1 - abs(s_res) ** 2
        per_ff = []
        for o, fg in zip(ffs, FF):
            d = next(x for x in info if x["output"] == o)["data"]
            D = job.data(o, d["directivity"]["dataset"]).max()
            G = job.data(o, d["gain"]["dataset"]).max() if "gain" in d else float("nan")
            per_ff.append({"f": fg * 1e9, "D": float(D), "G": float(G), "radiated": d["radiated_power"],
                           "accepted": d.get("accepted_power"), "stimulated": d.get("stimulated_power"),
                           "keys": sorted(d)})
        fs = [x["f"] for x in per_ff]
        D = float(np.interp(f_res, fs, [x["D"] for x in per_ff]))
        G = float(np.interp(f_res, fs, [x["G"] for x in per_ff]))
        eff = float(np.interp(f_res, fs, [x["radiated"] / x["accepted"] for x in per_ff]))
        stim = [x["stimulated"] for x in per_ff]
        realized = (float(np.interp(f_res, fs, [x["G"] * x["accepted"] / x["stimulated"] for x in per_ff]))
                    if all(stim) else float("nan"))
        row = {"n": n, "job": job.id, "cells": m["cells"]["value"], "wall_s": job.wall, "f_res": f_res,
               "R_res": r_res, "D_dBi": 10 * np.log10(D), "G_dBi": 10 * np.log10(G), "efficiency": eff,
               "mismatch": mismatch, "realized_dBi": 10 * np.log10(realized) if realized == realized else None,
               "far": per_ff, **z_at}
        rows.append(row)
        print(n, job.id, round(job.wall, 1), json.dumps({a: b for a, b in row.items() if a != "far"}, default=float))
    last = rows[-1]
    if MONO:
        return mono_report(p, rows)
    metrics = {
        "first resonance GHz": {"value": last["f_res"] / 1e9, "reference": 1.0, "error": last["f_res"] / 1e9 - 1.0,
                                "tolerance": 0.03, "per_level": [r["f_res"] / 1e9 for r in rows],
                                "criterion": "between 0.97 and 1.03 GHz"},
        "R at resonance Ω": {"value": last["R_res"], "reference": 69.0, "error": last["R_res"] - 69.0,
                             "tolerance": 7.0, "per_level": [r["R_res"] for r in rows],
                             "criterion": "between 62 and 76 Ω"},
        "directivity dBi": {"value": last["D_dBi"], "reference": 2.15, "error": last["D_dBi"] - 2.15,
                            "tolerance": 0.10, "per_level": [r["D_dBi"] for r in rows],
                            "criterion": "between 2.05 and 2.25 dBi"},
    }
    if last["realized_dBi"] is not None:
        want = last["D_dBi"] + 10 * np.log10(last["efficiency"] * last["mismatch"])
        metrics["realized gain dBi"] = {"value": last["realized_dBi"], "reference": want,
                                        "error": last["realized_dBi"] - want, "tolerance": 0.05,
                                        "criterion": "D × efficiency × (1 − |S11|²), within 0.05 dB"}
    for r in rows:
        r["far"] = [{a: b for a, b in x.items() if a != "keys"} for x in r["far"]]
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "jobs": [r["job"] for r in rows],
           "project": p.id, "mesh_levels": LEVELS, "runtime_s": sum(r["wall_s"] for r in rows),
           "reference_source": "the file's ranges (finite wire; not 73.1 + j42.5 Ω)",
           "notes": "PEC thin wire (radius below a cell) through a 2 mm discrete port of 50 Ω."}
    oz.save_result("c26", res)
    print("c26", res["status"], json.dumps(metrics, default=float))


def mono_report(p, rows):
    dip = json.load(open(oz.RESULTS / "c26" / "result.json"))
    by_n = {r["n"]: r for r in dip["levels"]}
    metrics = {}
    for r in rows:
        d = by_n[r["n"]]
        tag = f"{r['n']:g} cpw"
        zr, zi = r["Z_at_dipole_resonance"]
        metrics[f"{tag} R at c26's resonance Ω"] = {"value": zr, "reference": d["R_res"] / 2,
                                                   "error": zr / (d["R_res"] / 2) - 1, "tolerance": 0.02,
                                                   "criterion": "half c26's R there, within 2 %"}
        metrics[f"{tag} X at c26's resonance Ω"] = {"value": zi, "reference": 0.0, "error": zi / (d["R_res"] / 2),
                                                   "tolerance": 0.02, "criterion": "0 (c26 resonates there), "
                                                   "relative to half c26's R"}
        metrics[f"{tag} directivity gain over c26 dB"] = {"value": r["D_dBi"] - d["D_dBi"], "reference": 3.0103,
                                                          "error": r["D_dBi"] - d["D_dBi"] - 3.0103, "tolerance": 0.5}
    for r in rows:
        r["far"] = [{a: b for a, b in x.items() if a != "keys"} for x in r["far"]]
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "jobs": [r["job"] for r in rows],
           "project": p.id, "mesh_levels": LEVELS, "runtime_s": sum(r["wall_s"] for r in rows),
           "reference_source": "image theory against c26 at the same mesh level",
           "notes": "Infinite ground only; the finite disc was not run."}
    oz.save_result("c27", res)
    print("c27", res["status"], json.dumps(metrics, default=float))


def disc(radii=(37.5, 75.0, 150.0, 300.0), n=40):
    """c27's monopole on PEC discs of these radii (mm) at one mesh level:
    how its resonance, resistance and directivity approach the infinite
    ground's (c27) as the disc grows. A trend, not pass/fail."""
    mono = {r["n"]: r for r in json.load(open(oz.RESULTS / "c27" / "result.json"))["levels"]}[n]
    rows = []
    for radius in radii:
        p = oz.Project(f"c27 monopole on a PEC disc, radius {radius:g} mm", f=(0.7, 1.3))
        side = radius + 60
        p.box("air", (-side, -side, -60), (side, side, 150), 0)
        p.node({"name": "disc", "kind": "sheet", "axis": "z", "at": "0", "material": 1,
                "profile": {"type": "circle", "center": oz.pt(0, 0, axes="xy"), "radius": oz.s(radius)}})
        p.node({"name": "wire", "kind": "wire", "material": 1, "radius": "0.5",
                "path": [oz.pt(0, 0, 0), oz.pt(0, 0, 71)]})
        p.excitation("feed", {"type": "discrete_port", "position": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 1),
                              "impedance": oz.s(Z0), "modes": [{"type": "tem", "polarization": {"angle": "0"}}]})
        s = p.output("S", {"type": "s_parameters"})
        ff = p.output("far field 1 GHz", {"type": "far_field", "frequency": "1"})
        st = p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu",
                     {"cells_per_wavelength": n, "frequency_points": 601, "stop": ("choice", "energy_decay"),
                      "level_db": -50})
        p.save()
        job = oz.run(p, st)
        f = job.data(s, "frequencies")
        S = job.data(s, "values")[:, 0, 0]
        z = Z0 * (1 + S) / (1 - S)
        f_res, r_res, _ = resonance(f, z)
        d = next(x for x in job.results()["outputs"] if x["output"] == ff)["data"]
        D = job.data(ff, d["directivity"]["dataset"])
        th = job.data(ff, d["theta"]["dataset"])
        i = np.unravel_index(int(np.argmax(D)), D.shape)
        rows.append({"radius_mm": radius, "radius_wavelengths": radius / 299.792458, "n": n, "job": job.id,
                     "project": p.id, "wall_s": job.wall, "f_res_GHz": f_res / 1e9, "R_res": r_res,
                     "Z_1GHz": [float(np.interp(1e9, f, z.real)), float(np.interp(1e9, f, z.imag))],
                     "D_dBi": float(10 * np.log10(D.max())), "peak_elevation_deg": float(90 - np.degrees(th[i[0]]))})
        print("c27 disc", json.dumps(rows[-1], default=float), flush=True)
    res = {"status": "INFO", "levels": rows, "jobs": [r["job"] for r in rows],
           "project": [r["project"] for r in rows], "mesh_levels": [n],
           "runtime_s": sum(r["wall_s"] for r in rows),
           "reference_source": f"c27's infinite ground at {n:g} cells per wavelength: resonance "
                               f"{mono['f_res'] / 1e9:.4f} GHz, R {mono['R_res']:.2f} Ω, D {mono['D_dBi']:.2f} dBi",
           "infinite": {"f_res_GHz": mono["f_res"] / 1e9, "R_res": mono["R_res"], "D_dBi": mono["D_dBi"]},
           "notes": "Zero-thickness PEC discs; the domain open on every face. The trend, not a pass/fail."}
    oz.save_result("c27_disc", res)
    print("c27_disc INFO", json.dumps(rows, default=float))


if __name__ == "__main__":
    if os.environ.get("CASE") == "c27_disc":
        disc()
    else:
        main()
