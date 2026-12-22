"""c24 and c25: a short current element in free space, its far field and
power, and the same element moved toward the absorbing boundary.

The element is one grid edge of length h with current I = 1 mA·m / h, so
I·l is the file's 1 mA·m and the analytic power is the file's 4.3895 mW.
The domain is ±(k + ½)·h, so the grid is uniform with lines at ±h/2 and the
element's ends lie on lines. The diagonal element is the x, y and z ones
driven together, each with amplitude 1/√3: three single-edge elements
half a cell apart.
"""

import json
import os
from common import *

F0 = 1e9
LAM = A.C0 / F0 * 1e3  # mm
HALF = 150.0  # mm, half the domain


def project(name, ks):
    p = oz.Project(name, f=(0.9, 1.1))
    p.box("air", (-HALF, -HALF, -HALF), (HALF, HALF, HALF), 0)
    ff = p.output("far field", {"type": "far_field", "frequency": oz.s(1)})
    bal = p.output("balance", {"type": "energy_balance"})
    return p, ff, bal


def element(p, name, at, axis, h, amp):
    """One edge along `axis` with its lower end at `at`."""
    return current_source(p, name, at, axis, h, amp)


def setup_for(p, name, h, extra=None):
    lam_min = A.C0 / 1.1e9 * 1e3
    return p.setup(name, "fdtd_3d_gpu", {"cells_per_wavelength": lam_min / h * 0.9995,
                                         "frequency_points": 21, "balance_points": 21}, **(extra or {}))


def directions(th, ph):
    T, P = np.meshgrid(th, ph, indexing="ij")
    return np.stack([np.sin(T) * np.cos(P), np.sin(T) * np.sin(P), np.cos(T)], -1)


def analyze(job, ff, bal, axis_vec, i_l):
    info = job.results()["outputs"]
    far = next(o for o in info if o["output"] == ff)["data"]
    near = next(o for o in info if o["output"] == bal)["data"]
    D = job.data(ff, far["directivity"]["dataset"])
    th, ph = job.data(ff, far["theta"]["dataset"]), job.data(ff, far["phi"]["dataset"])
    u = np.asarray(axis_vec, float) / np.linalg.norm(axis_vec)
    sin2 = 1 - (directions(th, ph) @ u) ** 2
    ref = 1.5 * sin2
    p_far = far["radiated_power"]
    f = job.data(bal, near["frequencies"]["dataset"])
    faces = job.data(bal, near["faces"]["dataset"]).sum(0)
    p_near = float(np.interp(F0, f, faces))
    p_ref = A.dipole_power(i_l, F0)
    return {
        "directivity_dB": float(10 * np.log10(D.max())),
        "directivity_ref_dB": float(10 * np.log10(ref.max())),
        "pattern_error": float(np.abs(D - ref).max() / 1.5),
        "power_W": p_far,
        "power_ref_W": p_ref,
        "power_error": p_far / p_ref - 1,
        "near_far": p_near / p_far - 1,
        "accepted_W": far.get("accepted_power"),
    }


def c24():
    ks = [int(k) for k in os.environ.get("KS", "20,40,80").split(",")]
    p, ff, bal = project("c24 short current element", ks)
    exc, setups = {}, {}
    for k in ks:
        h = 2 * HALF / (2 * k + 1)
        amp = 1e-3 / (h * 1e-3)
        a, b = h / 2, -h / 2
        exc[(k, "x")] = element(p, f"Jx h={h:.4f}", [b, a, a], "x", h, amp)
        exc[(k, "y")] = element(p, f"Jy h={h:.4f}", [a, b, a], "y", h, amp)
        exc[(k, "z")] = element(p, f"Jz h={h:.4f}", [a, a, b], "z", h, amp)
    for k in ks:
        h = 2 * HALF / (2 * k + 1)
        mine = [exc[(k, ax)] for ax in "xyz"]
        others = [e for e in exc.values() if e not in mine]
        for ax in "xyz":
            setups[(k, ax)] = setup_for(p, f"{ax}, h = {h:.4f} mm", h,
                                        {"excitations": [exc[(k, ax)]],
                                         "disabled": {"excitations": others}})
        drives = [{"excitation": e, "amplitude": oz.s(1 / np.sqrt(3))} for e in mine]
        setups[(k, "diagonal")] = setup_for(p, f"diagonal, h = {h:.4f} mm", h,
                                            {"simultaneous": {"drives": drives},
                                             "disabled": {"excitations": others}})
    p.save()
    rows, jobs, wall = {}, [], 0.0
    for k in ks:
        h = 2 * HALF / (2 * k + 1)
        for ax, vec in (("x", (1, 0, 0)), ("y", (0, 1, 0)), ("z", (0, 0, 1)), ("diagonal", (1, 1, 1))):
            st = setups[(k, ax)]
            m = oz.mesh(p, st)["values"]
            lines = [int(m[f"lines_{c}"]["value"]) for c in "xyz"]
            # 12 PML cells each side are counted too.
            assert lines == [2 * k + 2 + 24] * 3, (k, lines)
            job = oz.run(p, st)
            jobs.append(job.id)
            wall += job.wall
            r = analyze(job, ff, bal, vec, 1e-3)
            r.update(job=job.id, h_mm=h, cells=m["cells"]["value"])
            rows[f"{ax} k={k}"] = r
            print(ax, k, job.id, round(job.wall, 1), json.dumps({a: b for a, b in r.items() if a != "job"}))
    final = {key: r for key, r in rows.items() if key.endswith(f"k={ks[-1]}")}
    metrics = {}
    for key, r in final.items():
        ax = key.split()[0]
        metrics[f"{ax} directivity dB"] = {"value": r["directivity_dB"], "reference": r["directivity_ref_dB"],
                                           "error": r["directivity_dB"] - r["directivity_ref_dB"], "tolerance": 0.05}
        metrics[f"{ax} power W"] = {"value": r["power_W"], "reference": r["power_ref_W"],
                                    "error": r["power_error"], "tolerance": 0.02, "kind": "relative",
                                    "per_level": [rows[f"{ax} k={k}"]["power_W"] for k in ks]}
        metrics[f"{ax} pattern"] = {"value": r["pattern_error"], "reference": 0.0, "error": r["pattern_error"],
                                    "tolerance": 0.01, "criterion": "max |D − 1.5 sin²ψ| over the 5° grid, of the peak"}
        metrics[f"{ax} near vs far power"] = {"value": r["near_far"], "reference": 0.0, "error": r["near_far"],
                                              "tolerance": 0.01,
                                              "criterion": "energy balance's face fluxes over the far field's power"}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "jobs": jobs,
           "project": p.id, "runtime_s": wall, "mesh_levels": ks,
           "reference_source": "analytic: P = η0 π/3 (I l/λ)², D = 1.5 sin²ψ (references/analytic.py)",
           "notes": "Magnetic dual UNSUPPORTED: the 3D solvers have no magnetic current source. "
                    "Diagonal: the x, y, z elements driven together with amplitude 1/√3."}
    oz.save_result("c24", res)
    worst = max(metrics.items(), key=lambda kv: abs(kv[1]["error"]) / kv[1]["tolerance"])
    print("c24", res["status"], "worst", worst[0], worst[1])


def c25():
    k = int(os.environ.get("K", "40"))
    h = 2 * HALF / (2 * k + 1)
    amp = 1e-3 / (h * 1e-3)
    p, ff, bal = project("c25 element near the absorbing boundary", [k])
    lines = (np.arange(2 * k + 2) - k - 0.5) * h
    exc, where = {}, {}
    for frac in (0.5, 0.25, 0.125):
        x = lines[np.argmin(abs((HALF - lines) - frac * LAM))]
        where[frac] = float(HALF - x)
        exc[frac] = element(p, f"Jz {frac} λ from x_max", [x, h / 2, -h / 2], "z", h, amp)
    setups = {frac: setup_for(p, f"{frac} λ from x_max", h, {"excitations": [e]}) for frac, e in exc.items()}
    p.save()
    rows, jobs, wall = {}, [], 0.0
    for frac, st in setups.items():
        job = oz.run(p, st)
        jobs.append(job.id)
        wall += job.wall
        r = analyze(job, ff, bal, (0, 0, 1), 1e-3)
        r.update(job=job.id, distance_mm=where[frac], distance_wavelengths=where[frac] / LAM)
        rows[frac] = r
        print(frac, job.id, round(job.wall, 1), json.dumps({a: b for a, b in r.items() if a != "job"}))
    base = rows[0.5]
    metrics = {}
    for frac in (0.25, 0.125):
        r = rows[frac]
        dp = r["power_W"] / base["power_W"] - 1
        dd = 10 ** ((r["directivity_dB"] - base["directivity_dB"]) / 10) - 1
        tol = 0.02 if frac == 0.25 else float("inf")
        metrics[f"{frac} λ power change"] = {"value": dp, "reference": 0.0, "error": dp, "tolerance": tol}
        metrics[f"{frac} λ directivity change"] = {"value": dd, "reference": 0.0, "error": dd, "tolerance": tol}
        metrics[f"{frac} λ pattern"] = {"value": r["pattern_error"], "reference": 0.0, "error": 0.0,
                                         "tolerance": 1.0, "criterion": "reported only"}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": {str(a): b for a, b in rows.items()},
           "jobs": jobs, "project": p.id, "runtime_s": wall, "mesh_levels": [k],
           "reference_source": "the same element ½ λ from every face; analytic for each",
           "notes": "Pass criterion at ¼ λ only (< 2 % change); ⅛ λ and patterns reported."}
    oz.save_result("c25", res)
    print("c25", res["status"], json.dumps(metrics, default=float))


if __name__ == "__main__":
    {"c24": c24, "c25": c25}[sys.argv[1]]()
