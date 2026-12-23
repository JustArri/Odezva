"""c46: the same structure built two ways must give the same result, or a
clear error. Here: a 50 mm copper WR-90 (σ = 5.8·10⁷ S/m), its walls as
four copper slabs around the air (clean) and as air cut out of a copper
block (overlapping solids, the later one winning). Compared: the TE10
loss at 10 GHz from the energy balance, and the cutoff from where |S21|
rises, at the default subpixel 4 and at subpixel 1 (staircase)."""

import json
from common import *

A_, B_, L = 22.86, 10.16, 50.0
LEVELS = (15, 30, 60)


def build(name, cut):
    p = oz.Project(f"c46 WR-90 copper, {name}", f=(6, 12.4))
    p.domain(boundaries={"x_min": "electric", "x_max": "electric", "y_min": "electric", "y_max": "electric"})
    cu = p.material("copper", type="lossy_metal", sigma=5.8e7, mu_r=1)
    if cut:
        p.box("metal", (-1, -1, 0), (A_ + 1, B_ + 1, L), cu)
        p.box("guide", (0, 0, 0), (A_, B_, L), 0)
    else:
        p.box("left", (-1, -1, 0), (0, B_ + 1, L), cu)
        p.box("right", (A_, -1, 0), (A_ + 1, B_ + 1, L), cu)
        p.box("bottom", (0, -1, 0), (A_, 0, L), cu)
        p.box("top", (0, B_, 0), (A_, B_ + 1, L), cu)
    region = {"min": {"x": "0", "y": "0"}, "max": {"x": oz.s(A_), "y": oz.s(B_)}}
    for nm, face in (("port 1", "z_min"), ("port 2", "z_max")):
        p.excitation(nm, {"type": "waveguide_port", "face": face, "region": region,
                          "modes": [{"type": "eigenmode", "number": 1}]})
    s = p.output("S", {"type": "s_parameters"})
    bal = p.output("balance", {"type": "energy_balance"})
    sts = {(n, sp): p.setup(f"{n} cells per wavelength, subpixel {sp}", "fdtd_3d_gpu",
                            {"cells_per_wavelength": n, "frequency_points": 641, "balance_points": 641,
                             "subpixel": sp, "stop": ("choice", "duration"), "duration": 15})
           for n in LEVELS for sp in (4, 1)}
    p.save()
    return p, s, bal, sts


def measure(job, s, bal):
    f = job.data(bal, "e0m0.frequencies")
    inc = job.data(bal, "e0m0.incident")
    mats = job.data(bal, "e0m0.materials")
    i = int(np.argmin(abs(f - 10e9)))
    loss = float(-10 * np.log10(1 - mats[:, i].sum() / inc[i]) / (L * 1e-3))
    fs = job.data(s, "frequencies")
    s21 = abs(job.data(s, "values")[:, 1, 0])
    k = int(np.argmax(s21 > 0.5))
    cutoff = float(fs[k - 1] + (0.5 - s21[k - 1]) / (s21[k] - s21[k - 1]) * (fs[k] - fs[k - 1]))
    return loss, cutoff


def main():
    rows, wall = [], 0.0
    for name, cut in (("four slabs", False), ("cut out of a block", True)):
        p, s, bal, sts = build(name, cut)
        for (n, sp), st in sts.items():
            job = oz.run(p, st)
            wall += job.wall
            loss, cutoff = measure(job, s, bal)
            rows.append({"construction": name, "n": n, "subpixel": sp, "job": job.id, "project": p.id,
                         "wall_s": job.wall, "loss_dB_per_m": loss, "s21_half_GHz": cutoff / 1e9})
            print(name, n, sp, job.id, round(job.wall, 1), loss, cutoff / 1e9, flush=True)
    by = {(r["construction"], r["n"], r["subpixel"]): r for r in rows}
    metrics = {}
    for sp in (4, 1):
        for key, nm in (("loss_dB_per_m", "loss"), ("s21_half_GHz", "|S21| = ½ frequency")):
            errs = [by["cut out of a block", n, sp][key] / by["four slabs", n, sp][key] - 1 for n in LEVELS]
            metrics[f"subpixel {sp}: {nm}, cut vs slabs"] = {
                "value": by["cut out of a block", LEVELS[-1], sp][key],
                "reference": by["four slabs", LEVELS[-1], sp][key], "error": max(errs, key=abs),
                "tolerance": 0.005, "per_level": errs,
                "slabs_per_level": [by["four slabs", n, sp][key] for n in LEVELS],
                "criterion": "the worst over the three levels"}
    ok = all(abs(m["error"]) <= m["tolerance"] for m in metrics.values())
    res = {"status": "PASS" if ok else "FAIL", "metrics": metrics, "levels": rows, "jobs": [r["job"] for r in rows],
           "project": sorted({r["project"] for r in rows}), "mesh_levels": list(LEVELS), "runtime_s": wall,
           "reference_source": "the clean construction (four slabs); analytic loss 0.1084 dB/m, cutoff 6.557 GHz",
           "notes": "The two constructions compared at each of 15, 30, 60 cells per wavelength; the slabs' own "
                    "values per level show how the guide converges."}
    oz.save_result("c46", res)
    print("c46", res["status"], json.dumps(metrics, default=float))


if __name__ == "__main__":
    main()
