"""c08 straight WR-90, c09 WR-90 with a dielectric plug, c10 coaxial line."""

import sys
from common import *
from slab1d import metric, wrap, deg

A_WR, B_WR, LEN = 22.86, 10.16, 50.0
LEVELS = [15, 30, 60]  # cells per wavelength at the band's top


def wr90(name, plug=None, f=(8.2, 12.4)):
    p = oz.Project(name, f=f)
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    p.box("guide", (0, 0, 0), (A_WR, B_WR, LEN), 0)
    if plug:
        eps, z0, z1 = plug
        m = p.material("plug", epsilon_r=eps)
        p.box("plug", (0, 0, z0), (A_WR, B_WR, z1), m)
    return p


def add_ports(p, ref1=0.0, ref2=0.0):
    ids = []
    for name, face, ref in (("port 1", "z_min", ref1), ("port 2", "z_max", ref2)):
        kind = {"type": "waveguide_port", "face": face, "modes": [{"type": "eigenmode", "number": 1}]}
        if ref:
            kind["reference_plane"] = oz.s(-ref)
        ids.append(p.excitation(name, kind))
    return ids


def run_levels(p, outs, levels=LEVELS, points=421, solver="fdtd_3d_gpu", extra=None):
    setups = {n: p.setup(f"{n} cells per wavelength", solver,
                         dict({"cells_per_wavelength": n, "frequency_points": points, "level_db": -60,
                               "pml_cells": 24}, **(extra or {})))
              for n in levels}
    p.save()
    out = []
    for n, st in setups.items():
        m = oz.mesh(p, st)["values"]
        job = oz.run(p, st)
        d = {"n": n, "job": job.id, "wall_s": job.wall, "cells": m["cells"]["value"], "obj": job}
        for k, (o, ds) in outs.items():
            d[k] = job.data(o, ds)
        out.append(d)
        print(p.name, n, job.id, round(job.wall, 1), "s", int(m["cells"]["value"]), "cells")
    return out


def summarize(case, metrics, levels, project, ref_source, notes="", extra=None):
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    orders = [m["observed_order"] for m in metrics.values() if np.isfinite(m.get("observed_order", np.nan))]
    worst = max(metrics, key=lambda k: abs(metrics[k]["error"]) / metrics[k]["tolerance"])
    res = {"status": "PASS" if ok else "FAIL", "mesh_levels": [lv["n"] for lv in levels], "metrics": metrics,
           "worst": worst, "observed_order": float(np.median(orders)) if orders else float("nan"),
           "jobs": [lv["job"] for lv in levels], "project": project.id,
           "cells": [lv["cells"] for lv in levels],
           "runtime_s": sum(lv["wall_s"] for lv in levels), "reference_source": ref_source, "notes": notes}
    res.update(extra or {})
    oz.save_result(case, res)
    print(case, res["status"], worst, {k: v for k, v in metrics[worst].items() if k != "per_level"})
    return res


def c08():
    p = wr90("c08 WR-90 straight")
    add_ports(p)
    s_out = p.output("S", {"type": "s_parameters"})
    levels = run_levels(p, {"f": (s_out, "frequencies"), "S": (s_out, "values")})
    h = [1 / lv["n"] for lv in levels]
    f = levels[0]["f"]
    beta = A.te10_beta(A_WR * 1e-3, f).real
    ref_ph = -np.degrees(beta * LEN * 1e-3)
    metrics = {}
    s11db = [20 * np.log10(np.abs(lv["S"][:, 0, 0]).max()) for lv in levels]
    m = metric(s11db[-1], -50.0, 1e-9, per_level=s11db, h=h)
    m.update(error=max(0.0, s11db[-1] + 50), tolerance=1.0, criterion="max |S11| over 8.2–12.4 GHz below −50 dB")
    metrics["max S11 dB"] = m
    dev = [np.abs(np.abs(lv["S"][:, 1, 0]) - 1).max() for lv in levels]
    metrics["max ||S21|−1|"] = metric(dev[-1], 0.0, 0.005, per_level=dev, h=h)
    ph = [np.abs(wrap(np.degrees(np.unwrap(np.angle(lv["S"][:, 1, 0]))) - ref_ph)).max() for lv in levels]
    metrics["max |ΔargS21| deg"] = metric(ph[-1], 0.0, 1.0, per_level=ph, h=h)
    i10 = int(np.argmin(abs(f - 10e9)))
    un = [float(np.degrees(np.unwrap(np.angle(lv["S"][:, 1, 0])))[i10]) for lv in levels]
    # Unwrapped from the band's start, then put on the analytic branch.
    un = [u + 360 * round((ref_ph[i10] - u) / 360) for u in un]
    metrics["argS21 at 10 GHz unwrapped deg"] = metric(un[-1], -453.32, 1.0, per_level=un, h=h)
    for k in ("max |ΔargS21| deg", "argS21 at 10 GHz unwrapped deg"):
        metrics[k]["extrapolated"], metrics[k]["observed_order"] = oz.richardson(h, metrics[k]["per_level"])
    return summarize("c08_ports", metrics, levels, p, "analytic: TE10, β = √(k² − (π/a)²)")


def c08_decay():
    """TE10 below cutoff: the field's decay over 50 mm at 5 GHz, from probes."""
    # A narrow band about 5 GHz: a pulse reaching the 6.56 GHz cutoff leaves
    # slow waves there that linger along the whole guide.
    p = oz.Project("c08 WR-90 evanescent 5 GHz", f=(4.5, 5.5))
    # Open ends: the pulse's tail above cutoff would ring in a closed box.
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    L = 170.0
    p.box("guide", (0, 0, 0), (A_WR, B_WR, L), 0)
    src = current_source(p, "Jy", (11.43, 4.58, 20), "y", 1.0)
    probes = {z: probe(p, f"Ey z={z}", (11.43, 5.08, z), "y") for z in (50, 100)}
    levels = run_levels(p, {f"z{z}": (o, "e0m0.spectrum") for z, o in probes.items()} |
                        {"f": (probes[50], "e0m0.frequencies")}, levels=[15, 30, 60], points=201,
                        extra={"level_db": -80})
    h = [1 / lv["n"] for lv in levels]
    vals = []
    for lv in levels:
        i = int(np.argmin(abs(lv["f"] - 5e9)))
        vals.append(float(20 * np.log10(abs(lv["z50"][i] / lv["z100"][i]))))
    metrics = {"decay over 50 mm at 5 GHz dB": metric(vals[-1], 38.61, 0.3, per_level=vals, h=h)}
    metrics["decay over 50 mm at 5 GHz dB"]["extrapolated"], metrics["decay over 50 mm at 5 GHz dB"]["observed_order"] = oz.richardson(h, vals)
    return summarize("c08_decay", metrics, levels, p, "analytic: α = √((π/a)² − k²)")


def c09(uniform=False):
    z0, z1 = 22.0, 28.0
    p = wr90("c09 WR-90 dielectric plug" + (" uniform mesh" if uniform else ""), plug=(4, z0, z1))
    add_ports(p, ref1=z0, ref2=LEN - z1)
    s_out = p.output("S", {"type": "s_parameters"})
    levels = run_levels(p, {"f": (s_out, "frequencies"), "S": (s_out, "values")},
                        extra={"max_grading": 1.01} if uniform else None)
    h = [1 / lv["n"] for lv in levels]
    f = levels[0]["f"]
    metrics = {}
    for fg in (9, 10, 11, 12):
        i = int(np.argmin(abs(f - fg * 1e9)))
        r, t = A.wr90_plug(A_WR * 1e-3, 0.006, 4, f[i])
        for nm, ij, ref in (("S11", (0, 0), r), ("S21", (1, 0), t)):
            v = [complex(lv["S"][i, ij[0], ij[1]]) for lv in levels]
            metrics[f"{fg} GHz |{nm}|"] = metric(abs(v[-1]), abs(ref), 0.01, per_level=[abs(x) for x in v], h=h)
            m = metric(deg(v[-1]), deg(ref), 2.0, "deg", [deg(x) for x in v], h)
            metrics[f"{fg} GHz arg{nm}"] = m
    for m in metrics.values():
        pl = [m["reference"] + wrap(v - m["reference"]) for v in m["per_level"]] if "arg" in str(m) else m["per_level"]
        m["extrapolated"], m["observed_order"] = oz.richardson(h, pl)
    return summarize("c09" + ("_uniform" if uniform else ""), metrics, levels, p,
                     "analytic: TE10 through a full-height εr = 4 plug")


CASES = {"c08": lambda: (c08(), c08_decay()), "c08_decay": c08_decay, "c09": c09, "c09_uniform": lambda: c09(True)}


def coax(name, eps=1.0, sigma=None, f=(2, 12), tube=False, L=30.0):
    a, b = 1.52, 3.5
    p = oz.Project(name, f=f)
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    wall = p.material("copper", type="lossy_metal", sigma=sigma, mu_r=1) if sigma else 1
    fill = p.material("filling", epsilon_r=eps) if eps != 1 else 0
    if tube:
        # The outer conductor as a tube of its own: its inner face is the
        # metal's own surface.
        p.obj("outer", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, L), "radius": "4.5",
                        "inner_radius": oz.s(b)}, wall)
    else:
        p.box("outer", (-4.5, -4.5, 0), (4.5, 4.5, L), wall)
    p.obj("bore", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, L), "radius": oz.s(b)}, fill)
    p.obj("inner", {"type": "cylinder", "start": oz.pt(0, 0, 0), "end": oz.pt(0, 0, L), "radius": oz.s(a)}, wall)
    mode = {"type": "eigenmode", "number": 1,
            "voltage": {"position": {"x": oz.s(a), "y": "0"}, "end": {"x": oz.s(b), "y": "0"}},
            "current": {"min": {"x": "-2.5", "y": "-2.5"}, "max": {"x": "2.5", "y": "2.5"}}}
    for nm, face in (("port 1", "z_min"), ("port 2", "z_max")):
        p.excitation(nm, {"type": "waveguide_port", "face": face, "modes": [mode]})
    s_out = p.output("S", {"type": "s_parameters"})
    outs = {"f": (s_out, "frequencies"), "S": (s_out, "values"), "Z": (s_out, "line_impedances")}
    bal = None
    if sigma:
        bal = p.output("balance", {"type": "energy_balance"})
    return p, s_out, bal, outs


def c10():
    levels_r = [4, 8, 16]
    metrics, extra, jobs = {}, {}, []
    for label, eps in (("air", 1.0), ("εr=2.1", 2.1)):
        p, s_out, _, outs = coax(f"c10 coax {label}", eps=eps)
        setups = {n: p.setup(f"{n} cells per radius", "fdtd_3d_gpu",
                             {"cells_per_radius": n, "cells_per_wavelength": 20, "frequency_points": 201,
                              "stop": ("choice", "duration"), "duration": 10}) for n in levels_r}
        p.save()
        zs, s11 = [], []
        for n, st in setups.items():
            job = oz.run(p, st)
            jobs.append(job.id)
            f = job.data(s_out, "frequencies")
            Z = job.data(s_out, "line_impedances")
            S = job.data(s_out, "values")
            i = int(np.argmin(abs(f - 10e9)))
            zs.append(float(np.real(Z[i, 0])))
            s11.append(float(20 * np.log10(np.abs(S[:, 0, 0]).max())))
            print(label, n, job.id, round(job.wall, 1), zs[-1], s11[-1])
        ref = A.coax_z0(1.52e-3, 3.5e-3, eps)
        h = [1 / n for n in levels_r]
        m = metric(zs[-1], ref, 0.01 * ref, per_level=zs, h=h)
        m["extrapolated"], m["observed_order"] = oz.richardson(h, zs)
        metrics[f"Z0 {label} Ω"] = m
        m = metric(s11[-1], -40.0, 1.0, per_level=s11, h=h)
        m.update(error=max(0.0, s11[-1] + 40), criterion="max |S11| below −40 dB, referred to the line impedance")
        metrics[f"max S11 {label} dB"] = m
        extra[label] = p.id
    # Copper loss from the energy balance: what the walls absorb of what
    # comes in, with the outer conductor a tube, and cut into a block. The
    # driven mode enters two cells inside its port's face, so the line
    # before that plane loses nothing of it: the loss per meter is the
    # difference of a 60 mm and a 30 mm line's, whose ends are alike.
    for label, tube in (("tube", True), ("block with a bore", False)):
        totals = {}
        for length in (30.0, 60.0):
            p, s_out, bal, outs = coax(f"c10 coax copper loss, outer {label}, {length:g} mm", sigma=5.8e7,
                                       f=(8, 12), tube=tube, L=length)
            setups = {n: p.setup(f"{n} cells per radius", "fdtd_3d_gpu",
                                 {"cells_per_radius": n, "cells_per_wavelength": 20, "frequency_points": 201,
                                  "balance_points": 201, "stop": ("choice", "duration"), "duration": 10})
                      for n in levels_r}
            p.save()
            extra[f"loss {label}, {length:g} mm"] = p.id
            for n, st in setups.items():
                job = oz.run(p, st)
                jobs.append(job.id)
                f = job.data(bal, "e0m0.frequencies")
                inc = job.data(bal, "e0m0.incident")
                mats = job.data(bal, "e0m0.materials")
                i = int(np.argmin(abs(f - 10e9)))
                frac = float(mats[:, i].sum() / inc[i])
                totals[length, n] = -10 * np.log10(1 - frac)
                print("loss", label, length, n, job.id, totals[length, n] / (length * 1e-3))
        loss = [(totals[60.0, n] - totals[30.0, n]) / 0.030 for n in levels_r]
        ref = A.coax_loss_db_per_m(1.52e-3, 3.5e-3, 5.8e7, 10e9)
        h = [1 / n for n in levels_r]
        m = metric(loss[-1], ref, 0.05 * ref, per_level=loss, h=h)
        m["extrapolated"], m["observed_order"] = oz.richardson(h, loss)
        m["over 30 mm alone"] = [totals[30.0, n] / 0.030 for n in levels_r]
        metrics[f"copper loss at 10 GHz dB/m, outer {label}"] = m
    lv = [{"n": n, "job": j, "wall_s": 0, "cells": 0} for n, j in zip(levels_r * 3, jobs)]
    return summarize("c10", metrics, lv[:3], p, "analytic: Z0 = η/(2π) ln(b/a); α = Rs (1/a + 1/b)/(4π Z0)",
                     notes="Z0 from the port's line impedance (voltage path and current loop, V/I) at 10 GHz; "
                     "loss per meter from the energy balance's wall absorption, a 60 mm line's less a 30 mm line's; runs stop at 10 ns (fields ~10⁻⁶ of "
                     "their peak) because conformal walls through the open faces' PML grow later (see the report); jobs: " + ", ".join(jobs),
                     extra={"projects": extra})


CASES["c10"] = c10

if __name__ == "__main__":
    for c in sys.argv[1:]:
        CASES[c]()
