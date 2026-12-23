"""1D cases: layers between two waveguide ports (c17 normal incidence, c18,
c19, c22, c37) and lumped loads on a TEM line (c42)."""

import json
import os
import sys
from common import *

LEVELS = [40, 80, 160]  # cells per wavelength
PAD = 30.0  # mm of vacuum each side


def ports(p, modes=(0,), front=0.0, back=0.0, back_face="z_max"):
    ids = []
    for name, face, plane in (("port 1", "z_min", front), ("port 2", back_face, back)):
        if face is None:
            continue
        kind = {"type": "waveguide_port", "face": face,
                "modes": [{"type": "tem", "polarization": {"angle": oz.s(a)}} for a in modes]}
        if plane:
            kind["reference_plane"] = oz.s(-plane)
        ids.append(p.excitation(name, kind))
    return ids


def layers_project(name, layers, f, modes=(0,), materials=None):
    """`layers`: [(material kwargs, thickness mm)], between PAD of vacuum."""
    p = oz.Project(name, dimension="one", f=f)
    z = PAD
    p.box("air in", (0,), (PAD,), 0)
    cache = {}
    for i, (mat, d) in enumerate(layers):
        key = json.dumps(mat, sort_keys=True)
        if key not in cache:
            cache[key] = 0 if mat is None else p.material(f"m{len(cache)}", **mat)
        p.box(f"layer {i}", (z,), (z + d,), cache[key])
        z += d
    p.box("air out", (z,), (z + PAD,), 0)
    ports(p, modes, front=PAD, back=PAD)
    s_out = p.output("S", {"type": "s_parameters"})
    return p, s_out


def run_levels(p, s_out, points, solver="fdtd_1d", levels=LEVELS, extra=None):
    setups = {n: p.setup(f"{n} cells per wavelength", solver,
                         dict({"cells_per_wavelength": n, "frequency_points": points, "level_db": -80,
                               "min_cell_size": 0.001}, **(extra or {})))
              for n in levels}
    p.save()
    out = []
    for n, st in setups.items():
        job = oz.run(p, st)
        f = job.data(s_out, "frequencies")
        S = job.data(s_out, "values")
        out.append({"n": n, "job": job.id, "wall_s": job.wall, "f": f, "S": S})
    return out


def at(f, values, f0):
    i = int(np.argmin(abs(f - f0)))
    assert abs(f[i] / f0 - 1) < 1e-9, (f[i], f0)
    return values[i]


def deg(z):
    return float(np.degrees(np.angle(z)))


def wrap(d):
    return (d + 180) % 360 - 180


def metric(value, ref, tol, kind="abs", per_level=None, h=None):
    err = (value - ref) if kind == "abs" else wrap(value - ref)
    m = {"value": value, "reference": ref, "error": float(err), "tolerance": tol}
    if per_level is not None:
        errs = [(v - ref) if kind == "abs" else wrap(v - ref) for v in per_level]
        m["per_level"] = per_level
        m["error_order"] = oz.observed_order(h, errs)
        if kind == "deg":
            per_level = [ref + e for e in errs]
        m["extrapolated"], m["observed_order"] = oz.richardson(h, per_level)
    return m


def finish(case, metrics, levels, project, ref_source, notes="", converge_keys=None):
    h = [1 / lv["n"] for lv in levels]
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    orders = [m["observed_order"] for m in metrics.values() if np.isfinite(m.get("observed_order", np.nan))]
    order = float(np.median(orders)) if orders else float("nan")
    worst = max(metrics.items(), key=lambda kv: abs(kv[1]["error"]) / kv[1]["tolerance"])
    res = {"status": "PASS" if ok else "FAIL", "mesh_levels": [lv["n"] for lv in levels],
           "metrics": metrics, "observed_order": order, "worst": worst[0],
           "jobs": [lv["job"] for lv in levels], "project": project.id,
           "runtime_s": sum(lv["wall_s"] for lv in levels), "reference_source": ref_source, "notes": notes}
    oz.save_result(case, res)
    print(case, res["status"], "worst", worst[0], json.dumps(worst[1], default=float)[:200], "order", order)
    return res


def slab_metrics(levels, targets, tag="", mag_tol=0.01, ph_tol=2.0, i=1, j=0, ref_i=0):
    """targets: [(f Hz, R ref complex, T ref complex, name)]"""
    metrics = {}
    h = [1 / lv["n"] for lv in levels]
    for f0, r, t, name in targets:
        S = [lv["S"] for lv in levels]
        fs = levels[0]["f"]
        s11 = [complex(at(fs, s[:, ref_i, ref_i], f0)) for s in S]
        s21 = [complex(at(fs, s[:, i, j], f0)) for s in S]
        metrics[f"{name}|R|"] = metric(abs(s11[-1]), abs(r), mag_tol, per_level=[abs(x) for x in s11], h=h)
        metrics[f"{name}|T|"] = metric(abs(s21[-1]), abs(t), mag_tol, per_level=[abs(x) for x in s21], h=h)
        if abs(r) > 0.05:
            metrics[f"{name} argR"] = metric(deg(s11[-1]), deg(r), ph_tol, "deg", [deg(x) for x in s11], h)
        if abs(t) > 0.05:
            metrics[f"{name} argT"] = metric(deg(s21[-1]), deg(t), ph_tol, "deg", [deg(x) for x in s21], h)
    return metrics


def c17():
    d = 6.0
    rows = [("εr=4", dict(epsilon_r=4), 4), ("εr=2 μr=3", dict(epsilon_r=2, mu_r=3), None),
            ("εr=4(1-0.1j)", dict(epsilon_r=4, sigma=2 * np.pi * 10e9 * A.EPS0 * 0.4), None)]
    metrics, lvls = {}, []
    for name, mat, _ in rows:
        p, s_out = layers_project(f"c17 slab {name} normal", [(mat, d)], (8, 12))
        levels = run_levels(p, s_out, 401)
        eps = mat.get("epsilon_r", 1) - 1j * mat.get("sigma", 0) / (2 * np.pi * 10e9 * A.EPS0)
        r, t = A.layered([(eps, mat.get("mu_r", 1), d * 1e-3)], 10e9)
        metrics.update(slab_metrics(levels, [(10e9, r, t, name + " 0° ")]))
        lvls.append((p, levels))
    return finish("c17_normal", metrics, lvls[0][1], lvls[0][0],
                  "analytic: Fresnel layer (transfer matrix), e^{jωt}",
                  notes="normal-incidence rows; projects: " + ", ".join(p.name for p, _ in lvls)
                  + "; jobs: " + ", ".join(lv["job"] for _, l in lvls for lv in l)), lvls


def c18():
    d = 6.0
    models = {
        "Drude": dict(epsilon_r=1, electric_dispersion=[{"type": "drude", "plasma_frequency": "10",
                                                          "collision_frequency": oz.s(1e9 / (2 * np.pi) / 1e9)}]),
        "Debye": dict(epsilon_r=2, electric_dispersion=[{"type": "debye", "delta": "8", "relaxation_time": "0.01"}]),
        "Lorentz": dict(epsilon_r=2, electric_dispersion=[{"type": "lorentz", "delta": "2", "resonance_frequency": "10",
                                                           "damping": "1"}]),
    }
    eps_ref = {"Drude": lambda f: A.drude_eps(f, 1, 10e9, 1e9),
               "Debye": lambda f: A.debye_eps(f, 2, 10, 10e-12),
               "Lorentz": lambda f: A.lorentz_eps(f, 2, 4, 10e9, 2 * np.pi * 0.5e9)}
    metrics, all_jobs, first = {}, [], None
    for name, mat in models.items():
        p, s_out = layers_project(f"c18 slab {name}", [(mat, d)], (4, 16))
        levels = run_levels(p, s_out, 1201)
        first = first or (p, levels)
        all_jobs += [lv["job"] for lv in levels]
        tg = []
        for fg in (5, 8, 15):
            r, t = A.layered([(eps_ref[name](fg * 1e9), 1, d * 1e-3)], fg * 1e9)
            tg.append((fg * 1e9, r, t, f"{name} {fg} GHz "))
        m = slab_metrics(levels, tg, mag_tol=0.02, ph_tol=3.0)
        metrics.update({k: v for k, v in m.items() if "|" in k})  # the file lists magnitudes
    return finish("c18", metrics, first[1], first[0], "analytic: dispersive layer, e^{jωt}",
                  notes="jobs: " + ", ".join(all_jobs))


def c19():
    mat = dict(epsilon_r=2, anisotropy={"x": {"epsilon_r": "4"}})
    p, s_out = layers_project("c19 uniaxial slab", [(mat, 10.0)], (8, 12), modes=(45, 135))
    levels = run_levels(p, s_out, 401)
    rc, rx, tc, tx = A.uniaxial_slab(2, 4, 0.010, 10e9)
    # Terminals: port 1 at 45° (0), 135° (1); port 2 at 45° (2), 135° (3).
    h = [1 / lv["n"] for lv in levels]
    S = [lv["S"] for lv in levels]
    fs = levels[0]["f"]
    get = lambda i, j: [abs(complex(at(fs, s[:, i, j], 10e9))) for s in S]
    metrics = {}
    for name, (i, j), ref in (("Tco", (2, 0), tc), ("Tcross", (3, 0), tx), ("Rco", (0, 0), rc), ("Rcross", (1, 0), rx)):
        v = get(i, j)
        metrics[name] = metric(v[-1], abs(ref), 0.02, per_level=v, h=h)
    return finish("c19", metrics, levels, p, "analytic: uniaxial slab split into its two linear eigenwaves")


def c22():
    p = oz.Project("c22 Salisbury screen", dimension="one", f=(7, 11))
    p.domain(boundaries={"z_min": "open", "z_max": "electric"})
    p.box("air", (0,), (30 + 7.4948,), 0)
    p.element("sheet", {"position": oz.pt(30, axes="z"),
                        "circuit": {"type": "rlc", "topology": "parallel", "resistance": "376.73"}})
    ports(p, back_face=None)
    s_out = p.output("S", {"type": "s_parameters"})
    levels = run_levels(p, s_out, 401)
    h = [1 / lv["n"] for lv in levels]
    metrics = {}
    for fg, ref in ((8, -15.90), (9, -22.05)):
        v = [20 * np.log10(abs(complex(at(lv["f"], lv["S"][:, 0, 0], fg * 1e9)))) for lv in levels]
        metrics[f"{fg} GHz dB"] = metric(v[-1], ref, 0.5, per_level=v, h=h)
    v = [20 * np.log10(abs(complex(at(lv["f"], lv["S"][:, 0, 0], 10e9)))) for lv in levels]
    m = metric(v[-1], -40.0, 1.0, per_level=v, h=h)
    m["error"] = max(0.0, v[-1] + 40.0)  # a bound: below −40 dB passes
    m["criterion"] = "below -40 dB"
    metrics["10 GHz dB"] = m
    return finish("c22", metrics, levels, p, "analytic: Salisbury screen, sheet of η0 before a PEC")


def c37():
    lam = A.C0 / 10e9 * 1e3
    layers = []
    for _ in range(8):
        layers += [(dict(epsilon_r=4), lam / 8), (None, lam / 4)]
    layers = layers[:-1]  # the last air quarter-wave is the outside air
    p, s_out = layers_project("c37 Bragg stack", layers, (4, 12))
    levels = run_levels(p, s_out, 801)
    h = [1 / lv["n"] for lv in levels]
    metrics = {}
    full = []
    for _ in range(8):
        full += [(4, 1, lam / 8 * 1e-3), (1, 1, lam / 4 * 1e-3)]
    for fg in (5, 7, 10):
        _, t = A.layered(full, fg * 1e9)
        ref = 20 * np.log10(abs(t))
        v = [20 * np.log10(abs(complex(at(lv["f"], lv["S"][:, 1, 0], fg * 1e9)))) for lv in levels]
        metrics[f"S21 {fg} GHz dB"] = metric(v[-1], ref, 0.5 if fg == 10 else 0.17, per_level=v, h=h)
    return finish("c37", metrics, levels, p, "analytic: quarter-wave stack (transfer matrix)",
                  notes="tolerance: 0.02 in |S21| expressed in dB at 5 and 7 GHz (0.17 dB); 0.5 dB at the −42 dB stop band")


CASES = {"c17": c17, "c18": c18, "c19": c19, "c22": c22, "c37": c37}


def c42():
    """Lumped loads ending a TEM line of η0: in 1D a sheet element per square is
    the lumped element across a PMC-walled parallel-plate line with w = h."""
    z0 = 376.73
    L_line, delta = 30.0, 0.05
    w0 = 2 * np.pi * 1.5e9
    loads = {
        "R=Z0": {"topology": "series", "resistance": oz.s(z0)},
        "R=2Z0": {"topology": "series", "resistance": oz.s(2 * z0)},
        "R=Z0/2": {"topology": "series", "resistance": oz.s(z0 / 2)},
        "C X=-Z0 @1.5GHz": {"topology": "series", "capacitance": oz.s(1 / (w0 * z0) * 1e12)},
        "L X=+Z0 @1.5GHz": {"topology": "series", "inductance": oz.s(z0 / w0 * 1e9)},
        "series RLC f0=2GHz": {"topology": "series", "resistance": oz.s(z0), "inductance": "40",
                               "capacitance": oz.s(1 / ((2 * np.pi * 2e9) ** 2 * 40e-9) * 1e12)},
        "parallel RLC f0=2GHz": {"topology": "parallel", "resistance": oz.s(z0), "inductance": "4",
                                 "capacitance": oz.s(1 / ((2 * np.pi * 2e9) ** 2 * 4e-9) * 1e12)},
        "short (R=1 mΩ)": {"topology": "series", "resistance": "0.001"},
        "open (no element)": None,
    }

    def z_load(c, f):
        w = 2 * np.pi * f
        R = float(c.get("resistance", 0)) if c else 0
        L = float(c.get("inductance", 0)) * 1e-9 if c else 0
        C = float(c.get("capacitance", 0)) * 1e-12 if c and "capacitance" in c else None
        if c["topology"] == "series":
            return R + 1j * w * L + (1 / (1j * w * C) if C else 0)
        y = (1 / R if R else 0) + (1 / (1j * w * L) if L else 0) + (1j * w * C if C else 0)
        return 1 / y

    p = oz.Project("c42 lumped loads on a TEM line", dimension="one", f=(0.5, 10))
    p.domain(boundaries={"z_min": "open", "z_max": "magnetic"})
    p.box("line", (0,), (L_line + delta,), 0)
    ports(p, back_face=None, front=L_line)
    s_out = p.output("S", {"type": "s_parameters"})
    ids = {}
    for name, c in loads.items():
        if c is not None:
            ids[name] = p.element(name, {"position": oz.pt(L_line, axes="z"), "circuit": dict(c, type="rlc")})
    levels = (40, 80, 160)
    setups = {}
    for name in loads:
        others = [i for n, i in ids.items() if n != name]
        for n in levels:
            setups[name, n] = p.setup(f"{name}, {n} cells per wavelength", "fdtd_1d",
                                      {"cells_per_wavelength": n, "frequency_points": 951,
                                       "min_cell_size": 0.001, "level_db": -80},
                                      disabled={"elements": others} if others else {})
    p.save()
    metrics, jobs, curves = {}, [], {}
    for name, c in loads.items():
        worst = []
        for n in levels:
            job = oz.run(p, setups[name, n])
            jobs.append(job.id)
            f = job.data(s_out, "frequencies")
            g = job.data(s_out, "values")[:, 0, 0]
            curves[name] = g
            if c is None or name.startswith("short"):
                continue
            zl = np.array([z_load(c, x) for x in f])
            # The open stub of δ beyond the sheet loads it in parallel.
            y_stub = 1j * np.tan(2 * np.pi * f / A.C0 * delta * 1e-3) / z0
            zl_stub = 1 / (1 / zl + y_stub)
            ref = (zl_stub - z0) / (zl_stub + z0)
            band = f <= 3e9
            d = np.abs(g - ref)
            worst.append((float(d[band].max()), float(d.max())))
        if worst:
            metrics[f"{name} max|ΔΓ| ≤3 GHz"] = {"value": worst[-1][0], "reference": 0.0,
                                                 "error": worst[-1][0], "tolerance": 0.03,
                                                 "per_level": [w[0] for w in worst],
                                                 "max_to_10GHz": worst[-1][1]}
    # Parasitics of the sheet from the short and open ends.
    w = 2 * np.pi * f
    zs = z0 * (1 + curves["short (R=1 mΩ)"]) / (1 - curves["short (R=1 mΩ)"])
    yo = (1 - curves["open (no element)"]) / (1 + curves["open (no element)"]) / z0
    par = {"L_short_nH_median": float(np.median(zs.imag / w) * 1e9),
           "C_open_pF_median": float(np.median(yo.imag / w) * 1e12),
           "C_stub_expected_pF": float(A.EPS0 * delta * 1e-3 * 1e12)}
    ok = all(m["error"] <= m["tolerance"] for m in metrics.values())
    worst = max(metrics, key=lambda k: metrics[k]["error"])
    res = {"status": "PASS" if ok else "FAIL", "mesh_levels": list(levels), "metrics": metrics, "worst": worst,
           "parasitics": par, "jobs": jobs, "project": p.id, "observed_order": float("nan"),
           "reference_source": "analytic: Γ = (Z_L − Z0)/(Z_L + Z0) with the 0.05 mm open stub beyond the sheet",
           "notes": "1D line of η0 per square = PMC-walled parallel plate, w = h; 40, 80, 160 cells per wavelength, "
                    "the parasitics from the finest"}
    oz.save_result("c42", res)
    print("c42", res["status"], worst, metrics[worst], par)


CASES["c42"] = c42

if __name__ == "__main__":
    for c in sys.argv[1:]:
        CASES[c]()
