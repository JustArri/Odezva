"""c11: circular waveguide cutoffs from the 3D ports' mode solver, and the
two TE11 polarizations' separation. c13: stripline and microstrip line
impedances (from a run's port line impedance, voltage path and current
loop) and the microstrip's effective permittivity (from the port mode)."""

import json
import os
from common import *

LEVELS = [float(x) for x in os.environ.get("LEVELS", "15,30,60").split(",")]


def c11():
    p = oz.Project("c11 circular waveguide", f=(7, 11))
    p.domain(boundaries={f: "electric" for f in ("x_min", "x_max", "y_min", "y_max")})
    p.box("metal", (-13, -13, 0), (13, 13, 40), 1)
    p.obj("guide", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, 40), "radius": "12"}, 0)
    for nm, face in (("port 1", "z_min"), ("port 2", "z_max")):
        p.excitation(nm, {"type": "waveguide_port", "face": face,
                          "modes": [{"type": "eigenmode", "number": i} for i in (1, 2, 3)]})
    p.output("S", {"type": "s_parameters"})
    setups = {n: p.setup(f"{n:g} cells per wavelength", "fdtd_3d_gpu", {"cells_per_wavelength": n}) for n in LEVELS}
    p.save()
    rows = []
    for n, st in setups.items():
        r = oz.port_modes(p, st)
        a = r["arrays"]
        cut = a["0.cutoff"]["values"]
        shape = a["0.e_u"]["shape"]
        eu = np.array(a["0.e_u"]["values"]).reshape(shape)
        ev = np.array(a["0.e_v"]["values"]).reshape(shape)
        v0 = np.concatenate([eu[0].ravel(), ev[0].ravel()])
        v1 = np.concatenate([eu[1].ravel(), ev[1].ravel()])
        overlap = abs(v0 @ v1) / np.linalg.norm(v0) / np.linalg.norm(v1)
        rows.append({"n": n, "cutoffs": cut[:3], "grid": shape[1:], "te11_overlap": float(overlap)})
        print("c11", n, cut[:3], shape, overlap)
    from scipy import special
    te11 = special.jnp_zeros(1, 1)[0] * A.C0 / (2 * np.pi * 0.012)
    tm01 = special.jn_zeros(0, 1)[0] * A.C0 / (2 * np.pi * 0.012)
    h = [1 / r["n"] for r in rows]
    metrics = {}
    for name, idx, ref in (("TE11 a", 0, te11), ("TE11 b", 1, te11), ("TM01", 2, tm01)):
        vals = [r["cutoffs"][idx] / 1e9 for r in rows]
        ext, order = oz.richardson(h, vals)
        metrics[f"{name} cutoff GHz"] = {"value": vals[-1], "reference": ref / 1e9, "error": vals[-1] / (ref / 1e9) - 1,
                                         "tolerance": 0.005, "per_level": vals, "extrapolated": ext,
                                         "observed_order": order}
    metrics["TE11 polarizations' overlap"] = {"value": rows[-1]["te11_overlap"], "reference": 0.0,
                                               "error": rows[-1]["te11_overlap"], "tolerance": 0.01,
                                               "criterion": "two separate, orthogonal TE11 modes"}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "project": p.id, "jobs": [],
           "mesh_levels": LEVELS, "runtime_s": 0.0, "reference_source": "Bessel zeros (scipy)",
           "notes": "Cutoffs from the port mode solver (POST /jobs/port-modes), no time stepping."}
    oz.save_result("c11", res)
    print("c11", res["status"], json.dumps(metrics, default=float))


def strip_project(kind):
    if kind == "stripline":
        p = oz.Project("c13 stripline", f=(0.5, 1.5))
        p.domain(boundaries={f: "electric" for f in ("x_min", "x_max", "y_min", "y_max")})
        sub = p.material("εr 2.2", epsilon_r=2.2)
        p.box("substrate", (-10, 0, 0), (10, 3, 20), sub)
        at, half = 1.5, 1.0
        volt = {"position": {"x": "0", "y": "0"}, "end": {"x": "0", "y": oz.s(at)}}
        loop = {"min": {"x": "-2", "y": "0.75"}, "max": {"x": "2", "y": "2.25"}}
    else:
        p = oz.Project("c13 microstrip", f=(0.5, 1.5))
        p.domain(boundaries={f: "electric" for f in ("x_min", "x_max", "y_min", "y_max")})
        sub = p.material("εr 4.4", epsilon_r=4.4)
        p.box("air", (-15, 0, 0), (15, 10, 20), 0)
        p.box("substrate", (-15, 0, 0), (15, 1.6, 20), sub)
        at, half = 1.6, 1.5
        volt = {"position": {"x": "0", "y": "0"}, "end": {"x": "0", "y": oz.s(at)}}
        loop = {"min": {"x": "-3", "y": "0.8"}, "max": {"x": "3", "y": "2.4"}}
    p.node({"name": "strip", "kind": "sheet", "axis": "y", "at": oz.s(at), "material": 1,
            "profile": {"type": "box", "min": oz.pt(-half, 0, axes="xz"), "max": oz.pt(half, 20, axes="xz")}})
    mode = {"type": "eigenmode", "number": 1, "voltage": volt, "current": loop}
    for nm, face in (("port 1", "z_min"), ("port 2", "z_max")):
        p.excitation(nm, {"type": "waveguide_port", "face": face, "modes": [mode]})
    s = p.output("S", {"type": "s_parameters"})
    return p, s


def c13_reanalyze():
    """Recompute c13's metrics from its saved jobs: |Z| (the voltage path
    runs from the ground to the strip, so V/I comes out negative) and the
    microstrip's εeff from the port modes of its saved setups."""
    r = json.load(open(oz.RESULTS / "c13" / "result.json"))
    refs = {"stripline": (A.stripline_z0(2e-3, 3e-3, 2.2), None)}
    refs["microstrip"] = A.microstrip_hj(3e-3, 1.6e-3, 4.4)
    metrics = {}
    for kind, pid in zip(("stripline", "microstrip"), r["project"]):
        rows = r["levels"][kind]
        for k, row in enumerate(rows):
            row["Z"] = abs(row["Z"])
            spec = oz.get(f"{oz.EDITOR}/projects/{pid}/setups/{k}/job-spec")
            pm = oz.post(f"{oz.RUNTIME}/jobs/port-modes", spec)
            row["neff"] = pm["arrays"]["0.n_eff"]["values"][:1]
            row["mode_frequency"] = pm["values"]["mode_frequency"]["value"]
        z_ref, e_ref = refs[kind]
        h = [row["cell_mm"] for row in rows]
        vals = [row["Z"] for row in rows]
        ext, order = oz.richardson(h, vals)
        tol = 0.02 if kind == "microstrip" else 0.01
        metrics[f"{kind} Z0 Ω"] = {"value": vals[-1], "reference": z_ref, "error": vals[-1] / z_ref - 1,
                                    "tolerance": tol, "per_level": vals, "extrapolated": ext, "observed_order": order}
        if e_ref is not None:
            ev = [float(row["neff"][0]) ** 2 for row in rows]
            ext, order = oz.richardson(h, ev)
            metrics[f"{kind} εeff"] = {"value": ev[-1], "reference": e_ref, "error": ev[-1] / e_ref - 1,
                                        "tolerance": 0.02, "per_level": ev, "extrapolated": ext,
                                        "observed_order": order,
                                        "criterion": "at the port's mode frequency (the band's center, 1 GHz)"}
    r["metrics"] = metrics
    r["status"] = "PASS" if all(abs(m["error"]) <= m["tolerance"] for m in metrics.values()) else "FAIL"
    r["notes"] += " Reanalyzed: |Z| and εeff from the port modes."
    oz.save_result("c13", r)
    print("c13", r["status"], json.dumps(metrics, default=float))


# The lines in their boxes, quasi-static (references/strip_static.py,
# cells 0.1, 0.05 and 0.025 mm, Richardson at order 0.99). The stripline's
# matches the exact value of an unbounded one; the microstrip's cover at
# 6.25 h and walls 5 w off take 1.7 % off the open line's Z0
# (Hammerstad–Jensen 50.617 Ω, εeff 3.3255).
BOXED = {"stripline": (57.3778, None), "microstrip": (49.7695, 3.25434)}


def c13_metrics(levels):
    """Each line's Z0 and the microstrip's εeff, judged by the Richardson
    limit: a zero-thickness strip's edges make any grid method converge at
    first order, as the reference's own finite differences do."""
    metrics = {}
    for kind, rows in levels.items():
        z_ref, e_ref = BOXED[kind]
        h = [r["cell_mm"] for r in rows]
        vals = [abs(r["Z"]) for r in rows]
        ext, order = oz.richardson(h, vals)
        tol = 0.02 if kind == "microstrip" else 0.01
        metrics[f"{kind} Z0 Ω"] = {"value": ext, "reference": z_ref, "error": ext / z_ref - 1, "tolerance": tol,
                                    "per_level": vals, "extrapolated": ext, "observed_order": order,
                                    "criterion": "the Richardson limit of three levels"}
        if e_ref is not None and rows[-1]["neff"]:
            ev = [float(r["neff"][0]) ** 2 for r in rows]
            ext, order = oz.richardson(h, ev)
            metrics[f"{kind} εeff"] = {"value": ext, "reference": e_ref, "error": ext / e_ref - 1,
                                        "tolerance": 0.02, "per_level": ev, "extrapolated": ext,
                                        "observed_order": order,
                                        "criterion": "the Richardson limit, at the port's mode frequency (1 GHz)"}
    return metrics


def c13_rejudge():
    """c13's saved levels against the boxed references."""
    r = json.load(open(oz.RESULTS / "c13" / "result.json"))
    r["metrics"] = c13_metrics(r["levels"])
    r["status"] = "PASS" if all(abs(m["error"]) <= m["tolerance"] for m in r["metrics"].values()) else "FAIL"
    r["reference_source"] = REFERENCE_SOURCE
    oz.save_result("c13", r)
    print("c13", r["status"], json.dumps(r["metrics"], default=float))


REFERENCE_SOURCE = ("the lines in their boxes, quasi-static (references/strip_static.py); the stripline's equals "
                    "the exact unbounded value")


def c13():
    levels, projects, jobs, wall = {}, [], [], 0.0
    for kind in ("stripline", "microstrip"):
        p, s = strip_project(kind)
        # Cells in the substrate of b/6, b/12, b/24 (stripline) or h/4, h/8,
        # h/16 (microstrip): the line's cross-section, not the wavelength,
        # sets them.
        eps, size = (2.2, 3.0 / 6) if kind == "stripline" else (4.4, 1.6 / 4)
        lam = A.C0 / 1.5e9 * 1e3
        cells = {n: size / 2 ** k for k, n in enumerate(LEVELS)}
        setups = {n: p.setup(f"cells {cells[n]:g} mm in the substrate", "fdtd_3d_gpu",
                             {"cells_per_wavelength": lam / (cells[n] * np.sqrt(eps)) * 0.9995,
                              "frequency_points": 101}) for n in LEVELS}
        p.save()
        projects.append(p.id)
        rows = []
        for n, st in setups.items():
            pm = oz.port_modes(p, st)
            neff = pm["arrays"].get("0.n_eff", {}).get("values")
            job = oz.run(p, st)
            jobs.append(job.id)
            wall += job.wall
            f = job.data(s, "frequencies")
            Z = job.data(s, "line_impedances")
            S = job.data(s, "values")
            i = int(np.argmin(abs(f - 1e9)))
            rows.append({"n": n, "cell_mm": cells[n], "job": job.id, "Z": float(abs(np.real(Z[i, 0]))), "neff": neff,
                         "S11_dB_max": float(20 * np.log10(abs(S[:, 0, 0]).max())),
                         "pm_keys": sorted(pm["arrays"])})
            print(kind, n, job.id, round(job.wall, 1), rows[-1]["Z"], neff, rows[-1]["S11_dB_max"])
        levels[kind] = rows
    metrics = c13_metrics(levels)
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": levels, "project": projects,
           "jobs": jobs, "mesh_levels": LEVELS, "runtime_s": wall,
           "reference_source": REFERENCE_SOURCE,
           "notes": "Zero-thickness PEC sheets; stripline walls at x = ±10 mm, microstrip in a box 30 × 10 mm. "
                    "Tolerance: stripline 1 % (exact), microstrip 2 % (the file's)."}
    oz.save_result("c13", res)
    print("c13", res["status"], json.dumps(metrics, default=float))


def c14():
    """c13's stripline with a second strip 0.5 mm off: the odd and even
    modes' impedances from half models, strip 1 beside an electric or a
    magnetic wall on the symmetry plane, and how little the whole pair
    turns one mode into the other."""
    w, gap, b, eps = 2.0, 0.5, 3.0, 2.2
    z_even, z_odd = A.coupled_stripline(w * 1e-3, gap * 1e-3, b * 1e-3, eps)
    line = {"voltage": {"position": {"x": oz.s(gap / 2 + w / 2), "y": "1.5"},
                        "end": {"x": oz.s(gap / 2 + w / 2), "y": "0"}},
            "current": {"min": {"x": oz.s(gap / 4), "y": "0.75"}, "max": {"x": "4", "y": "2.25"}}}

    def project(kind):
        p = oz.Project(f"c14 coupled stripline, {kind}", f=(0.5, 1.5))
        walls = {f: "electric" for f in ("x_min", "x_max", "y_min", "y_max")}
        if kind == "even":
            walls["x_min"] = "magnetic"
        p.domain(boundaries=walls)
        x0 = -8.0 if kind == "pair" else 0.0
        p.box("substrate", (x0, 0, 0), (8, 3, 8), p.material("εr 2.2", epsilon_r=eps))
        strips = [("strip 1", gap / 2)] + ([("strip 2", -gap / 2 - w)] if kind == "pair" else [])
        for name, start in strips:
            p.node({"name": name, "kind": "sheet", "axis": "y", "at": "1.5", "material": 1,
                    "profile": {"type": "box", "min": oz.pt(start, 0, axes="xz"),
                                "max": oz.pt(start + w, 8, axes="xz")}})
        if kind == "pair":
            modes = [{"type": "eigenmode", "number": k} for k in (1, 2)]
        else:
            modes = [dict({"type": "eigenmode", "number": 1}, **line)]
        for nm, face in (("port 1", "z_min"), ("port 2", "z_max")):
            p.excitation(nm, {"type": "waveguide_port", "face": face, "modes": modes})
        return p, p.output("S", {"type": "s_parameters"})

    lam = A.C0 / 1.5e9 * 1e3
    # Cells of 0.25, 0.125 and 0.0625 mm: 1, 2 and 4 from strip to wall.
    cells = {n: 0.25 / 2 ** k for k, n in enumerate(LEVELS)}
    rows, jobs, wall, projects = {}, [], 0.0, []
    for kind in ("odd", "even", "pair"):
        p, s = project(kind)
        setups = {n: p.setup(f"cells {cells[n]:g} mm in the substrate", "fdtd_3d_gpu",
                             {"cells_per_wavelength": lam / (cells[n] * np.sqrt(eps)) * 0.9995,
                              "frequency_points": 101}) for n in LEVELS}
        p.save()
        projects.append(p.id)
        rows[kind] = []
        for n, st in setups.items():
            job = oz.run(p, st)
            jobs.append(job.id)
            wall += job.wall
            f = job.data(s, "frequencies")
            S = job.data(s, "values")
            i = int(np.argmin(abs(f - 1e9)))
            row = {"n": n, "cell_mm": cells[n], "job": job.id, "wall_s": job.wall}
            if kind == "pair":
                # Terminals: port 1 modes 1, 2, then port 2's.
                worst = max(abs(S[:, 1, 0]).max(), abs(S[:, 3, 0]).max(), abs(S[:, 2, 1]).max())
                row["conversion_dB"] = float(20 * np.log10(worst))
            else:
                row["Z"] = abs(float(np.real(job.data(s, "line_impedances")[i, 0])))
                row["S11_dB_max"] = float(20 * np.log10(abs(S[:, 0, 0]).max()))
            rows[kind].append(row)
            print("c14", kind, n, job.id, round(job.wall, 1), row)
    metrics = {}
    for kind, z in (("odd", z_odd), ("even", z_even)):
        h = [r["cell_mm"] for r in rows[kind]]
        vals = [r["Z"] for r in rows[kind]]
        ext, order = oz.richardson(h, vals)
        metrics[f"{kind} Z Ω"] = {"value": ext, "reference": float(z), "error": ext / z - 1, "tolerance": 0.01,
                                  "per_level": vals, "extrapolated": ext, "observed_order": order,
                                  "criterion": "the Richardson limit of three levels, as c13's"}
        metrics[f"{kind} |S11| dB"] = {"value": rows[kind][-1]["S11_dB_max"], "reference": -30.0,
                                       "error": max(0.0, rows[kind][-1]["S11_dB_max"] + 30), "tolerance": 0.0,
                                       "per_level": [r["S11_dB_max"] for r in rows[kind]],
                                       "criterion": "the half line's own mode matched: below −30 dB at the finest"}
    conv = [r["conversion_dB"] for r in rows["pair"]]
    metrics["mode conversion dB"] = {"value": conv[-1], "reference": -40.0, "error": max(0.0, conv[-1] + 40),
                                     "tolerance": 0.0, "per_level": conv,
                                     "criterion": "largest |S| from one mode to the other, below −40 dB"}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "project": projects, "jobs": jobs,
           "mesh_levels": LEVELS, "runtime_s": wall,
           "reference_source": f"Cohn's exact zero-thickness coupled stripline (even {z_even:.3f}, odd {z_odd:.3f} Ω)",
           "notes": "Two zero-thickness PEC strips w 2 mm, gap 0.5 mm, mid-way in b 3 mm, εr 2.2, walls at x = ±8 mm, "
                    "8 mm long. The pair's TEM modes are degenerate and any mix of them is a port mode; in a closed "
                    "box every TEM mode's mean transverse E is 0, so a TEM port's polarization cannot pick one "
                    "either. The odd mode's Z comes from a half model with an electric wall at x = 0, the even "
                    "mode's from one with a magnetic wall there."}
    oz.save_result("c14", res)
    print("c14", res["status"], json.dumps(metrics, default=float))


if __name__ == "__main__":
    for c in sys.argv[1:]:
        {"c11": c11, "c13": c13, "c14": c14, "c13_reanalyze": c13_reanalyze, "c13_rejudge": c13_rejudge}[c]()
