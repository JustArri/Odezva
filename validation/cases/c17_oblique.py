"""c17's oblique rows: the 6 mm εr = 4 slab at 45° and 63.435°, TE and TM,
in the 2D FDTD's Bloch-periodic cell with an oblique plane wave.

The slab spans z = 0…6 mm across a periodic x period; the wave comes from
−z. Tangential E (E_y for TE, E_x for TM) is probed 2 mm before and after
the slab, with the slab and without it (the same project, the slab left
out by the setup). With E_0 the field without the slab:
R = (E − E_0)/E_0 · e^{−2jk_z z_p} at the front probe,
T = E/E_0 · e^{−jk_z d} at the back probe, k_z = k cos θ: R at the front
face and T from the front face to the back one, phase along the normal.
The run's angle is exact at its center frequency, 10 GHz."""

import json
import os
from common import *

LEVELS = [float(x) for x in os.environ.get("LEVELS", "40,80,160").split(",")]
D = 6.0
F0 = 10e9
ROWS = [  # name, θ, pol, |R|, |T|, arg R, arg T
    ("45° TE", 45, "TE", 0.62691, 0.77909, 146.71, -123.29),
    ("45° TM", 45, "TM", 0.28889, 0.95736, 137.58, -132.42),
    ("63.435° TE", 63.435, "TE", 0.82494, 0.56523, 159.22, -110.78),
    ("63.435° TM", 63.435, "TM", 0.0, 1.0, None, -128.89),
]
PERIOD = 1.0
ZP = 2.0


def project(name, theta, pol):
    p = oz.Project(name, dimension="two", f=(9, 11))
    p.domain(boundaries={"x_min": "periodic", "x_max": "periodic", "z_min": "open", "z_max": "open"})
    p.box("air before", (0, -20), (PERIOD, 0), 0)
    slab = p.box("slab", (0, 0), (PERIOD, D), p.material("εr 4", epsilon_r=4))
    p.box("air after", (0, D), (PERIOD, D + 20), 0)
    p.excitation("plane wave", {"type": "plane_wave", "direction": {"theta": oz.s(theta), "phi": "0"},
                                "polarization": {"angle": "90" if pol == "TE" else "0"}, "amplitude": "1"})
    comp = "y" if pol == "TE" else "x"
    front = p.output("front", {"type": "field_probe", "field": "e", "component": comp,
                               "position": oz.pt(PERIOD / 2, -ZP, axes="xz")})
    back = p.output("back", {"type": "field_probe", "field": "e", "component": comp,
                             "position": oz.pt(PERIOD / 2, D + ZP, axes="xz")})
    return p, slab, front, back


def spectrum(job, o):
    info = job.results()["outputs"]
    d = next(i for i in info if i["output"] == o)["data"]
    return d


def main():
    metrics, levels, projects, jobs, wall = {}, {}, [], [], 0.0
    for name, theta, pol, rm, tm, rp, tp in ROWS:
        p, slab, front, back = project(f"c17 slab oblique {name}", theta, pol)
        setups = {}
        for n in LEVELS:
            st = {"cells_per_wavelength": n, "frequency_points": 201, "level_db": -60}
            setups[(n, True)] = p.setup(f"{n:g} cells per wavelength, slab", "fdtd_2d", st)
            setups[(n, False)] = p.setup(f"{n:g} cells per wavelength, empty", "fdtd_2d", st,
                                         disabled={"geometry": [slab]})
        p.save()
        projects.append(p.id)
        rs, ts = [], []
        k = 2 * np.pi * F0 / A.C0
        kz = k * np.cos(np.radians(theta))
        for n in LEVELS:
            vals = {}
            for with_slab in (True, False):
                job = oz.run(p, setups[(n, with_slab)])
                jobs.append(job.id)
                wall += job.wall
                for key, o in (("front", front), ("back", back)):
                    d = spectrum(job, o)
                    f = job.data(o, d["spectrum"]["frequencies"]["dataset"])
                    v = job.data(o, d["spectrum"]["values"]["dataset"])
                    i = int(np.argmin(abs(f - F0)))
                    assert abs(f[i] / F0 - 1) < 1e-9, f[i]
                    vals[(key, with_slab)] = complex(v[i])
            r = (vals[("front", True)] - vals[("front", False)]) / vals[("front", False)] * np.exp(-2j * kz * (-ZP * 1e-3))
            t = vals[("back", True)] / vals[("back", False)] * np.exp(-1j * kz * D * 1e-3)
            rs.append(r)
            ts.append(t)
            print(name, n, abs(r), np.degrees(np.angle(r)), abs(t), np.degrees(np.angle(t)))
        h = [1 / n for n in LEVELS]
        r_ref, t_ref = A.layered([(4, 1, D * 1e-3)], F0, np.radians(theta), pol)

        def m(vals, ref, tol, kind):
            if kind == "abs":
                per = [abs(x) for x in vals]
                err = per[-1] - abs(ref)
            else:
                per = [float(np.degrees(np.angle(x))) for x in vals]
                err = (per[-1] - float(np.degrees(np.angle(ref))) + 180) % 360 - 180
                per = [float(np.degrees(np.angle(ref))) + ((x - float(np.degrees(np.angle(ref))) + 180) % 360 - 180)
                       for x in per]
            ext, order = oz.richardson(h, per)
            return {"value": per[-1], "reference": abs(ref) if kind == "abs" else float(np.degrees(np.angle(ref))),
                    "error": float(err), "tolerance": tol, "per_level": per, "extrapolated": ext,
                    "observed_order": order}

        metrics[f"{name} |R|"] = m(rs, r_ref, 0.01, "abs")
        metrics[f"{name} |T|"] = m(ts, t_ref, 0.01, "abs")
        if rp is not None:
            metrics[f"{name} arg R"] = m(rs, r_ref, 2.0, "deg")
        metrics[f"{name} arg T"] = m(ts, t_ref, 2.0, "deg")
        levels[name] = {"R": [[x.real, x.imag] for x in rs], "T": [[x.real, x.imag] for x in ts]}
    ok = all(abs(v["error"]) <= v["tolerance"] for v in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": levels, "jobs": jobs,
           "project": projects, "mesh_levels": LEVELS, "runtime_s": wall,
           "reference_source": "transfer matrix, references/analytic.py layered (checked against the file)",
           "notes": "2D FDTD (fdtd_2d) Bloch-periodic cell, 1 mm period; R and T from probes with and without the slab."}
    oz.save_result("c17_oblique", res)
    print("c17_oblique", res["status"])
    for k_, v in metrics.items():
        print(k_, round(v["value"], 5), round(v["error"], 5), v.get("observed_order"))


if __name__ == "__main__":
    main()
