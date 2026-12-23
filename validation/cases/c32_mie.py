"""c32: a sphere under plane-wave incidence against the Mie series.

Radius 30 mm; far fields at ka = 0.5, 1, 2 and 3 (Tier 1). Two incidences:
along +z with E along x, and along +x with E along y. The bistatic RCS
σ = 4π |r E_s|² / |E_i|² over the whole θ–φ grid is compared with the
series, σ = cos²φ' σ_E(ψ) + sin²φ' σ_H(ψ), ψ the scattering angle and φ'
the azimuth from the E-plane."""

import json
import os
from common import *

R = 30.0  # mm
KA = [float(x) for x in os.environ.get("KA", "0.5,1,2,3").split(",")]
LEVELS = [float(x) for x in os.environ.get("LEVELS", "15,30,60").split(",")]
KINDS = os.environ.get("KINDS", "pec,dielectric").split(",")
LEVEL_DB = float(os.environ.get("LEVEL_DB", "-40"))
INC = [  # (name, θ, φ, polarization angle, k̂, Ê)
    ("+z, E along x", 0, 0, 0, (0, 0, 1), (1, 0, 0)),
    ("+x, E along y", 90, 0, 90, (1, 0, 0), (0, 1, 0)),
]


def freq(ka):
    return ka * A.C0 / (2 * np.pi * R * 1e-3)


def build(kind):
    p = oz.Project(f"c32 Mie sphere {kind}", f=(0.5, 5.0))
    p.box("air", (-60, -60, -60), (60, 60, 60), 0)
    mat = 1 if kind == "pec" else p.material("εr 4", epsilon_r=4)
    p.obj("sphere", {"type": "sphere", "center": oz.pt(0, 0, 0), "radius": oz.s(R)}, mat)
    exc = [p.excitation(name, {"type": "plane_wave", "direction": {"theta": str(t), "phi": str(ph)},
                               "polarization": {"angle": str(pol)}, "amplitude": "1"})
           for name, t, ph, pol, _, _ in INC]
    ffs = {ka: p.output(f"far field ka={ka:g}", {"type": "far_field", "frequency": oz.s(freq(ka) / 1e9)})
           for ka in KA}
    return p, exc, ffs


def reference(ka, kind, th, ph, k, e):
    m = None if kind == "pec" else 2.0
    T, P = np.meshgrid(th, ph, indexing="ij")
    r = np.stack([np.sin(T) * np.cos(P), np.sin(T) * np.sin(P), np.cos(T)], -1)
    k, e = np.asarray(k, float), np.asarray(e, float)
    h = np.cross(k, e)
    psi = np.arccos(np.clip(r @ k, -1, 1))
    phi = np.arctan2(r @ h, r @ e)
    se, sh = A.mie_bistatic(ka, psi.ravel(), m=m, pec=kind == "pec")
    sig = np.cos(phi) ** 2 * se.reshape(psi.shape) + np.sin(phi) ** 2 * sh.reshape(psi.shape)
    return sig, r


def run(kind):
    p, exc, ffs = build(kind)
    setups = {n: p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu",
                         {"cells_per_wavelength": n, "frequency_points": 101,
                          "stop": ("choice", "energy_decay"), "level_db": LEVEL_DB}) for n in LEVELS}
    p.save()
    rows = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        info = job.results()["outputs"]
        row = {"n": n, "job": job.id, "cells": m["cells"]["value"], "wall_s": job.wall, "per": {}}
        for (name, *_, k, e), x in zip(INC, exc):
            for ka, o in ffs.items():
                d = next(i for i in info if i["output"] == o and i["terminal"]["excitation"] == x)["data"]
                th, ph = job.data(o, d["theta"]["dataset"]), job.data(o, d["phi"]["dataset"])
                et, ep = job.data(o, d["e_theta"]["dataset"]), job.data(o, d["e_phi"]["dataset"])
                sig = 4 * np.pi * (abs(et) ** 2 + abs(ep) ** 2) / (np.pi * (R * 1e-3) ** 2)
                ref, r = reference(ka, kind, th, ph, k, e)
                back = np.argmin(np.einsum("ijk,k->ij", r, k).ravel())
                # Total scattering: σ over the sphere of directions / 4π.
                w = np.sin(th)[:, None] * np.ones_like(ph)[None, :] * (th[1] - th[0]) * (ph[1] - ph[0])
                qsca = float((sig * w).sum() / (4 * np.pi))
                strong = ref > ref.max() * 1e-2
                dev = 10 * np.log10(sig[strong] / ref[strong])
                row["per"][f"{name} ka={ka:g}"] = {
                    "back": float(sig.ravel()[back]), "back_ref": float(ref.ravel()[back]),
                    "back_dB": float(10 * np.log10(sig.ravel()[back] / ref.ravel()[back])),
                    "qsca": qsca, "qsca_ref": float(A.mie(ka, m=None if kind == "pec" else 2.0,
                                                          pec=kind == "pec")["qsca"]),
                    "pattern_max_dB": float(abs(dev).max()), "pattern_rms_dB": float(np.sqrt((dev ** 2).mean())),
                    "incident": d.get("incident_field")}
        rows.append(row)
        print(kind, n, job.id, round(job.wall, 1),
              {key: round(v["back_dB"], 3) for key, v in row["per"].items()})
    return p, rows


def main():
    metrics, levels, projects = {}, {}, []
    for kind in KINDS:
        p, rows = run(kind)
        projects.append(p.id)
        levels[kind] = rows
        last = rows[-1]["per"]
        for key, v in last.items():
            ka = float(key.split("ka=")[1])
            metrics[f"{kind} {key} backscatter dB"] = {
                "value": v["back"], "reference": v["back_ref"], "error": v["back_dB"],
                "tolerance": 0.3 if 0.5 <= ka <= 3 else 0.5,
                "per_level": [r["per"][key]["back_dB"] for r in rows]}
            metrics[f"{kind} {key} bistatic max dB"] = {
                "value": v["pattern_max_dB"], "reference": 0.0, "error": 0.0, "tolerance": 1.0,
                "criterion": "reported only: max |Δ| in dB where σ_ref > 1 % of its peak"}
            if ka == 1:
                metrics[f"{kind} {key} Qsca"] = {"value": v["qsca"], "reference": v["qsca_ref"],
                                                 "error": v["qsca"] / v["qsca_ref"] - 1, "tolerance": 1.0,
                                                 "criterion": "reported only (5° grid sum)"}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": levels, "project": projects,
           "jobs": [r["job"] for rows in levels.values() for r in rows], "mesh_levels": LEVELS,
           "runtime_s": sum(r["wall_s"] for rows in levels.values() for r in rows),
           "reference_source": "Mie series, references/analytic.py (checked against the file's table)",
           "notes": "Radius 30 mm; σ from the far field of the scattered field per unit incident E; "
                      "runs stop at the default −40 dB, which with a plane wave is measured against the energy left "
                      "once it has crossed the domain. Against the pulse's peak it cut the weak low-ka scattering "
                      "short (PEC ka 0.5 −0.36 dB and ka 1 −0.06 dB at 30 cells per wavelength), and c32 needed "
                      "−60 dB."}
    oz.save_result("c32", res)
    print("c32", res["status"])
    for k, m in metrics.items():
        if "backscatter" in k:
            print(k, round(m["error"], 3))


if __name__ == "__main__":
    main()
