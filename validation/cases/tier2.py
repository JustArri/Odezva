"""Tier 2 cases built on the same pieces: c33 (PEC plate RCS), c45 (a
lossless cavity over 10⁶ steps), c47 (coaxial 50–25–50 Ω step) and c52
(lossy dielectric sphere's absorption)."""

import json
import os
from common import *
from guides import coax

LEVELS = [float(x) for x in os.environ.get("LEVELS", "10,20,40").split(",")]


def result(case, metrics, rows, projects, ref, notes, levels):
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "project": projects,
           "jobs": [r["job"] for r in rows if "job" in r], "mesh_levels": levels,
           "runtime_s": sum(r.get("wall_s", 0) for r in rows), "reference_source": ref, "notes": notes}
    oz.save_result(case, res)
    print(case, res["status"], json.dumps(metrics, default=float))


def conv(vals, h, ref, tol, rel=False, **kw):
    ext, order = oz.richardson(h, vals)
    err = vals[-1] / ref - 1 if rel else vals[-1] - ref
    return dict({"value": vals[-1], "reference": ref, "error": err, "tolerance": tol, "per_level": vals,
                 "extrapolated": ext, "observed_order": order}, **kw)


def c33():
    """A 5λ × 5λ PEC sheet at 10 GHz, lit broadside from +z; backscatter."""
    lam = A.C0 / 10e9 * 1e3
    side = 5 * lam
    p = oz.Project("c33 PEC plate 5λ", f=(9, 11))
    p.box("air", (-side / 2 - 15, -side / 2 - 15, -15), (side / 2 + 15, side / 2 + 15, 15), 0)
    p.node({"name": "plate", "kind": "sheet", "axis": "z", "at": "0", "material": 1,
            "profile": {"type": "box", "min": oz.pt(-side / 2, -side / 2, axes="xy"),
                        "max": oz.pt(side / 2, side / 2, axes="xy")}})
    p.excitation("plane wave", {"type": "plane_wave", "direction": {"theta": "180", "phi": "0"},
                                "polarization": {"angle": "0"}, "amplitude": "1"})
    ff = p.output("far field", {"type": "far_field", "frequency": "10"})
    setups = {n: p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu", {"cells_per_wavelength": n})
              for n in LEVELS}
    p.save()
    rows = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        d = next(i for i in job.results()["outputs"] if i["output"] == ff)["data"]
        th = job.data(ff, d["theta"]["dataset"])
        et, ep = job.data(ff, d["e_theta"]["dataset"]), job.data(ff, d["e_phi"]["dataset"])
        i0 = int(np.argmin(abs(th)))
        sig = 4 * np.pi * (abs(et[i0, 0]) ** 2 + abs(ep[i0, 0]) ** 2) / (lam * 1e-3) ** 2
        rows.append({"n": n, "job": job.id, "wall_s": job.wall, "cells": m["cells"]["value"],
                     "rcs_dB": float(10 * np.log10(sig))})
        print("c33", n, job.id, round(job.wall, 1), rows[-1]["rcs_dB"])
    ref = A.plate_rcs_db(side * 1e-3, 10e9)
    metrics = {"broadside RCS dB re λ²": conv([r["rcs_dB"] for r in rows], [1 / n for n in LEVELS], ref, 0.5)}
    result("c33", metrics, rows, p.id, "physical optics 4πA²/λ² (exact in the large-plate limit)",
           "Zero-thickness PEC sheet; backscatter from the far field at θ = 0.", LEVELS)


def c34():
    """A triangular trihedral of edge 5λ at 10 GHz (three PEC sheets in the
    coordinate planes), lit along its symmetry axis; backscatter."""
    lam = A.C0 / 10e9 * 1e3
    a = 5 * lam
    p = oz.Project("c34 trihedral 5λ", f=(9, 11))
    p.box("air", (-10, -10, -10), (a + 10, a + 10, a + 10), 0)
    for axis, axes in (("x", "yz"), ("y", "xz"), ("z", "xy")):
        pts = [oz.pt(0, 0, axes=axes), oz.pt(a, 0, axes=axes), oz.pt(0, a, axes=axes)]
        p.node({"name": f"face across {axis}", "kind": "sheet", "axis": axis, "at": "0", "material": 1,
                "profile": {"type": "polygon", "points": pts}})
    th = float(np.degrees(np.arccos(1 / np.sqrt(3))))
    p.excitation("plane wave", {"type": "plane_wave", "direction": {"theta": oz.s(180 - th), "phi": "225"},
                                "polarization": {"angle": "0"}, "amplitude": "1"})
    ff = p.output("far field", {"type": "far_field", "frequency": "10"})
    setups = {n: p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu", {"cells_per_wavelength": n})
              for n in LEVELS}
    p.save()
    rows = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        d = next(i for i in job.results()["outputs"] if i["output"] == ff)["data"]
        t, ph = job.data(ff, d["theta"]["dataset"]), job.data(ff, d["phi"]["dataset"])
        et, ep = job.data(ff, d["e_theta"]["dataset"]), job.data(ff, d["e_phi"]["dataset"])
        sig = 4 * np.pi * (abs(et) ** 2 + abs(ep) ** 2) / (lam * 1e-3) ** 2
        i, j = int(np.argmin(abs(np.degrees(t) - th))), int(np.argmin(abs(np.degrees(ph) - 45)))
        rows.append({"n": n, "job": job.id, "wall_s": job.wall, "cells": m["cells"]["value"],
                     "rcs_dB": float(10 * np.log10(sig[i, j])), "theta_deg": float(np.degrees(t[i])),
                     "peak_dB": float(10 * np.log10(sig.max()))})
        print("c34", n, job.id, round(job.wall, 1), rows[-1])
    import sbr
    ref = sbr.trihedral_axis_db(a * 1e-3, 10e9, 80)
    metrics = {"backscatter on the axis dB re λ²": conv([r["rcs_dB"] for r in rows], [1 / n for n in LEVELS],
                                                        ref, 1.0)}
    metrics["backscatter on the axis dB re λ²"]["high_frequency_limit"] = A.trihedral_rcs_db(a * 1e-3, 10e9)
    sweep = HERE.parent / "results" / "c34_sweep" / "result.json"
    if sweep.exists():
        off = [r["rcs_dB"] - sbr.trihedral_axis_db(r["edge_wavelengths"] * lam * 1e-3, 10e9, 80)
               for r in json.load(open(sweep))["levels"]]
        metrics["mean over the 3λ–15λ sweep, FDTD − PO dB"] = {
            "value": float(np.mean(off)), "reference": 0.0, "error": float(np.mean(off)), "tolerance": 0.3,
            "rms_dB": float(np.sqrt(np.mean(np.square(off)))), "per_size": off}
    result("c34", metrics, rows, p.id,
           "shooting and bouncing rays with physical optics at every bounce, 80 rays per wavelength "
           "(references/sbr.py); it leaves out the plates' edge currents, of order λ/a, hence 1 dB at 5λ",
           f"Direction on the 5° far-field grid nearest the axis (θ = {rows[-1]['theta_deg']:.1f}° for "
           f"{th:.2f}°, φ = 45°). The high-frequency limit 4πa⁴/(3λ²), which the case was first held to, is "
           "PO's own limit at large a; the sweep's sizes are c34_sweep's runs.", LEVELS)


def c34_sweep(sizes=(3, 4, 4.25, 4.5, 4.75, 5, 5.25, 5.5, 5.75, 6, 7, 8, 9, 10, 12, 15), cells=10):
    """c34's trihedral at edges of 3λ to 15λ, at 10 cells per wavelength
    (5λ moves by 0.02 dB from 10 to 40): how far the backscatter ripples
    about the high-frequency limit, which its edges' terms, of order λ/a,
    make it do."""
    lam = A.C0 / 10e9 * 1e3
    th = float(np.degrees(np.arccos(1 / np.sqrt(3))))
    rows = []
    for size in sizes:
        a = size * lam
        p = oz.Project(f"c34 trihedral {size:g}λ, size sweep", f=(9, 11))
        p.box("air", (-10, -10, -10), (a + 10, a + 10, a + 10), 0)
        for axis, axes in (("x", "yz"), ("y", "xz"), ("z", "xy")):
            pts = [oz.pt(0, 0, axes=axes), oz.pt(a, 0, axes=axes), oz.pt(0, a, axes=axes)]
            p.node({"name": f"face across {axis}", "kind": "sheet", "axis": axis, "at": "0", "material": 1,
                    "profile": {"type": "polygon", "points": pts}})
        p.excitation("plane wave", {"type": "plane_wave", "direction": {"theta": oz.s(180 - th), "phi": "225"},
                                    "polarization": {"angle": "0"}, "amplitude": "1"})
        ff = p.output("far field", {"type": "far_field", "frequency": "10"})
        st = p.setup(f"{cells:g} cells per wavelength", "fdtd_3d_gpu", {"cells_per_wavelength": cells})
        p.save()
        job = oz.run(p, st)
        d = next(i for i in job.results()["outputs"] if i["output"] == ff)["data"]
        t, ph = job.data(ff, d["theta"]["dataset"]), job.data(ff, d["phi"]["dataset"])
        et, ep = job.data(ff, d["e_theta"]["dataset"]), job.data(ff, d["e_phi"]["dataset"])
        sig = 4 * np.pi * (abs(et) ** 2 + abs(ep) ** 2) / (lam * 1e-3) ** 2
        i, j = int(np.argmin(abs(np.degrees(t) - th))), int(np.argmin(abs(np.degrees(ph) - 45)))
        go = A.trihedral_rcs_db(a * 1e-3, 10e9)
        rcs = float(10 * np.log10(sig[i, j]))
        rows.append({"edge_wavelengths": size, "job": job.id, "project": p.id, "wall_s": job.wall,
                     "rcs_dB": rcs, "go_dB": go, "over_go_dB": rcs - go})
        print("c34 sweep", size, job.id, round(rcs - go, 3))
    oz.save_result("c34_sweep", {"status": "INFO", "levels": rows, "runtime_s": sum(r["wall_s"] for r in rows),
                                 "notes": "backscatter on the axis over the high-frequency limit, per edge"})


def c45():
    """The c01 box with one source, run for 10⁶ steps: the field's mean
    square over the first and last tenth after the pulse must agree."""
    p = oz.Project("c45 lossless cavity 10^6 steps", f=(5.5, 11))
    p.domain(boundaries="electric", padding=0)
    p.box("cavity", (0, 0, 0), (30, 20, 40), 0)
    current_source(p, "J", (7, 6, 9), "y", 1.0)
    outs = {c: probe(p, f"E{c}", (23, 13, 31), c) for c in "xyz"}
    lam = A.C0 / 11e9 * 1e3
    m0 = None
    st = p.setup("h = 1 mm, 10^6 steps", "fdtd_3d_gpu",
                 {"cells_per_wavelength": lam / 1.0 * 0.9995, "stop": ("choice", "duration"), "duration": 1}, )
    p.save()
    m0 = oz.mesh(p, st)["values"]
    dt = m0["dt"]["value"]
    duration_ns = 1.0e6 * dt * 1e9
    oz.patch(f"{p.url}/setups/{st}", {"setup": {"solver": "fdtd_3d_gpu", "settings": {
        "cells_per_wavelength": oz.s(lam / 1.0 * 0.9995), "stop": {"choice": "duration"},
        "duration": oz.s(duration_ns), "frequency_points": "11"}}})
    p.save()
    job = oz.run(p, st, timeout=1800)
    rows = [{"job": job.id, "wall_s": job.wall, "dt": dt, "duration_ns": duration_ns}]
    metrics = {}
    for c, o in outs.items():
        v = job.data(o, "e0m0.values")
        n = len(v)
        a, b = v[n // 20: n // 20 + n // 10], v[-n // 10:]
        drift = float((b ** 2).mean() / (a ** 2).mean() - 1)
        rows[0][f"E{c}_steps"] = n
        rows[0][f"E{c}_drift"] = drift
        metrics[f"E{c} mean-square drift"] = {"value": drift, "reference": 0.0, "error": drift, "tolerance": 1e-3,
                                              "criterion": "last tenth over the tenth after the pulse"}
        print("c45", c, n, drift)
    result("c45", metrics, rows, p.id, "a lossless cavity keeps its energy",
           "No energy diagnostic in the 3D solvers: the probes' mean squares stand for it.", [1.0])


def c47():
    """50–25–50 Ω air coax: inner 1.52 / 2.307 / 1.52 mm, middle 30 mm."""
    a, b, mid = 1.52, 3.5, 2.307
    p = oz.Project("c47 coax step 50-25-50", f=(1, 9))
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    p.box("outer", (-4.5, -4.5, 0), (4.5, 4.5, 50), 1)
    p.obj("bore", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 50), "radius": oz.s(b)}, 0)
    p.obj("inner", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 50), "radius": oz.s(a)}, 1)
    p.obj("middle", {"type": "cylinder", "start": oz.pt(0, 0, 10), "end": oz.pt(0, 0, 40), "radius": oz.s(mid)}, 1)
    mode = {"type": "eigenmode", "number": 1,
            "voltage": {"position": {"x": oz.s(a), "y": "0"}, "end": {"x": oz.s(b), "y": "0"}},
            "current": {"min": {"x": "-2.5", "y": "-2.5"}, "max": {"x": "2.5", "y": "2.5"}}}
    for nm, face in (("port 1", "z_min"), ("port 2", "z_max")):
        p.excitation(nm, {"type": "waveguide_port", "face": face, "modes": [mode]})
    s = p.output("S", {"type": "s_parameters"})
    levels = [4, 8, 16]
    setups = {n: p.setup(f"{n} cells per radius", "fdtd_3d_gpu",
                         {"cells_per_radius": n, "cells_per_wavelength": 20, "frequency_points": 801,
                          "level_db": -80}) for n in levels}
    p.save()
    fq = [A.C0 / (4 * 0.030), 3 * A.C0 / (4 * 0.030)]
    z1, z2 = A.coax_z0(a * 1e-3, b * 1e-3), A.coax_z0(mid * 1e-3, b * 1e-3)
    rows = []
    for n, st in setups.items():
        job = oz.run(p, st)
        f = job.data(s, "frequencies")
        S = job.data(s, "values")
        row = {"n": n, "job": job.id, "wall_s": job.wall}
        for k, f0 in enumerate(fq):
            s11 = np.interp(f0, f, abs(S[:, 0, 0]))
            s21 = np.interp(f0, f, abs(S[:, 1, 0]))
            row[f"S11_{k}"], row[f"S21_{k}"] = float(s11), float(s21)
        row["passivity"] = float(max(np.linalg.svd(S[i], compute_uv=False)[0] for i in range(len(f))))
        row["reciprocity"] = float(abs(S[:, 0, 1] - S[:, 1, 0]).max())
        rows.append(row)
        print("c47", n, job.id, round(job.wall, 1), json.dumps(row))
    h = [1 / n for n in levels]
    metrics = {}
    for k, f0 in enumerate(fq):
        r11, r21 = A.coax_step(z1, z2, 0.030, f0)
        metrics[f"|S11| at {f0 / 1e9:.3f} GHz"] = conv([r[f"S11_{k}"] for r in rows], h, abs(r11), 0.02)
        metrics[f"|S21| at {f0 / 1e9:.3f} GHz"] = conv([r[f"S21_{k}"] for r in rows], h, abs(r21), 0.02)
    metrics["passivity (max singular value)"] = {"value": rows[-1]["passivity"], "reference": 1.0,
                                                 "error": max(0.0, rows[-1]["passivity"] - 1.0), "tolerance": 0.005}
    metrics["reciprocity |S21 − S12|"] = {"value": rows[-1]["reciprocity"], "reference": 0.0,
                                         "error": rows[-1]["reciprocity"], "tolerance": 0.005}
    result("c47", metrics, rows, p.id, "TEM line sections from the radii (references/analytic.py coax_step)",
           "S referred to each port's line impedance; ideal step (no step capacitance) in the reference. "
           "The TDR step is c47_tdr.", levels)


def c47_tdr():
    """c47's 50 → 25 Ω step alone, each line 30 mm, both ports referred to
    the step: the far port takes the 25 Ω line's wave whole, so the
    reflection is the step's own. Its time-domain reflection, the band's
    S11 under a Hann window transformed to time, peaks at the step with
    Γ = (Z2 − Z1)/(Z2 + Z1) times the window's sum for a step without
    capacitance."""
    a, b, mid = 1.52, 3.5, 2.307
    p = oz.Project("c47 coax step 50-25, TDR", f=(1, 9))
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    p.box("outer", (-4.5, -4.5, 0), (4.5, 4.5, 60), 1)
    p.obj("bore", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 60), "radius": oz.s(b)}, 0)
    p.obj("inner", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 30), "radius": oz.s(a)}, 1)
    p.obj("middle", {"type": "cylinder", "start": oz.pt(0, 0, 30), "end": oz.pt(0, 0, 60), "radius": oz.s(mid)}, 1)
    for nm, face, r in (("port 1", "z_min", a), ("port 2", "z_max", mid)):
        mode = {"type": "eigenmode", "number": 1,
                "voltage": {"position": {"x": oz.s(r), "y": "0"}, "end": {"x": oz.s(b), "y": "0"}},
                "current": {"min": {"x": "-2.5", "y": "-2.5"}, "max": {"x": "2.5", "y": "2.5"}}}
        p.excitation(nm, {"type": "waveguide_port", "face": face, "modes": [mode], "reference_plane": "-30"})
    s = p.output("S", {"type": "s_parameters"})
    levels = [4, 8, 16]
    setups = {n: p.setup(f"{n} cells per radius", "fdtd_3d_gpu",
                         {"cells_per_radius": n, "cells_per_wavelength": 20, "frequency_points": 801,
                          "level_db": -80}) for n in levels}
    p.save()
    z1, z2 = A.coax_z0(a * 1e-3, b * 1e-3), A.coax_z0(mid * 1e-3, b * 1e-3)
    gamma = (z2 - z1) / (z2 + z1)
    rows = []
    for n, st in setups.items():
        job = oz.run(p, st)
        f = job.data(s, "frequencies")
        s11 = job.data(s, "values")[:, 0, 0]
        w = np.hanning(len(f))
        t = np.linspace(-0.5e-9, 0.5e-9, 1001)
        h = (s11 * w) @ np.exp(2j * np.pi * np.outer(f, t)) / w.sum()
        k = int(np.argmax(abs(h)))
        rows.append({"n": n, "job": job.id, "wall_s": job.wall, "gamma_tdr": float(h[k].real),
                     "gamma_tdr_imag": float(h[k].imag), "peak_ps": float(t[k] * 1e12)})
        print("c47 tdr", n, job.id, round(job.wall, 1), rows[-1], flush=True)
    metrics = {"TDR step Γ": conv([r["gamma_tdr"] for r in rows], [1 / n for n in levels], gamma, 0.01,
                                  criterion="the windowed impulse response's value at its peak, which lies at the "
                                            "step's reference plane")}
    result("c47_tdr", metrics, rows, p.id, "(Z2 − Z1)/(Z2 + Z1) from the radii, without the step's capacitance",
           "S11 over 1–9 GHz with a Hann window, transformed to time; both ports referred to the step. Port 2 is "
           "on the 25 Ω line and refers S to it, so it reflects nothing.", levels)


def c52():
    """R = 50 mm, εr = 41.5, σ = 0.97 S/m at 900 MHz: absorbed power."""
    p = oz.Project("c52 lossy sphere absorption", f=(0.8, 1.0))
    p.box("air", (-70, -70, -70), (70, 70, 70), 0)
    mat = p.material("tissue", epsilon_r=41.5, sigma=0.97)
    p.obj("sphere", {"type": "sphere", "center": oz.pt(0, 0, 0), "radius": "50"}, mat)
    p.excitation("plane wave", {"type": "plane_wave", "direction": {"theta": "0", "phi": "0"},
                                "polarization": {"angle": "0"}, "amplitude": "1"})
    bal = p.output("balance", {"type": "energy_balance"})
    setups = {n: p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu",
                         {"cells_per_wavelength": n, "balance_points": 21}) for n in LEVELS}
    p.save()
    m52 = np.sqrt(41.5 - 1j * 0.97 / (2 * np.pi * 900e6 * A.EPS0))
    q_ref = A.mie(2 * np.pi * 900e6 / A.C0 * 0.05, m=m52)["qabs"]
    rows = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        d = next(i for i in job.results()["outputs"] if i["output"] == bal)["data"]
        f = job.data(bal, d["frequencies"]["dataset"])
        mats = job.data(bal, d["materials"]["dataset"])
        pabs = float(np.interp(900e6, f, mats.sum(0)))
        q = pabs / (1 / (2 * A.ETA0) * np.pi * 0.05 ** 2)
        rows.append({"n": n, "job": job.id, "wall_s": job.wall, "cells": m["cells"]["value"], "qabs": q,
                     "P_mW_at_1W_per_m2": q * np.pi * 0.05 ** 2 * 1e3})
        print("c52", n, job.id, round(job.wall, 1), q)
    metrics = {"absorption efficiency": conv([r["qabs"] for r in rows], [1 / n for n in LEVELS], q_ref, 0.03,
                                             rel=True)}
    result("c52", metrics, rows, p.id, "Mie series (references/analytic.py), checked against the file",
           "Absorbed power from the energy balance's material row, per (1 V/m)² of incident E.", LEVELS)


if __name__ == "__main__":
    for c in sys.argv[1:]:
        {"c33": c33, "c34": c34, "c34_sweep": c34_sweep, "c45": c45, "c47": c47, "c47_tdr": c47_tdr,
         "c52": c52}[c]()
