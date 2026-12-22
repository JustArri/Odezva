"""Print the measured rows of the validation page from results/*/result.json:
per result, its status, worst metric (by error over tolerance), error,
tolerance, observed order and run time. Every number on the page comes
from these files."""

import json
import math
from pathlib import Path

RESULTS = Path(__file__).resolve().parent / "results"


def fmt(x, digits=4):
    if x is None:
        return "–"
    if isinstance(x, str):
        return x
    if not math.isfinite(x):
        return "–"
    if x == 0:
        return "0"
    a = abs(x)
    if a >= 1e4 or a < 1e-3:
        return f"{x:.{digits - 1}e}"
    return f"{x:.{digits}g}"


def row(case, r):
    metrics = r.get("metrics", {})
    scored = [(k, m) for k, m in metrics.items() if m.get("tolerance") not in (None, 0)
              and math.isfinite(m.get("tolerance", math.inf))]
    if not scored:
        return f"| {case} | {r.get('status')} | – | – | – | – | – |"
    k, m = max(scored, key=lambda kv: abs(kv[1]["error"]) / kv[1]["tolerance"])
    order = m.get("observed_order", r.get("observed_order"))
    t = r.get("runtime_s")
    return (f"| {case} | {r.get('status')} | {k} | {fmt(m['value'])} vs {fmt(m['reference'])} | "
            f"{fmt(m['error'], 2)} | {fmt(m['tolerance'], 2)} | {fmt(order, 2)} | {fmt(t, 3)} |")


def main():
    for d in sorted(RESULTS.iterdir()):
        f = d / "result.json"
        if d.name.endswith("_raw") or not f.exists():
            continue
        print(row(d.name, json.load(open(f))))


if __name__ == "__main__":
    main()
