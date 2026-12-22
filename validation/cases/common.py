import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "harness"))
sys.path.insert(0, str(HERE.parent / "references"))

import numpy as np  # noqa: E402
import odezva as oz  # noqa: E402
import analytic as A  # noqa: E402

GHZ = 1e9


def current_source(p, name, at, axis, h, amp=1.0):
    """A current source on one edge of length h along `axis` from `at`."""
    end = list(at)
    end["xyz".index(axis)] += h
    return p.excitation(name, {"type": "current_source", "position": oz.pt(*at), "end": oz.pt(*end),
                               "polarization": {"angle": "0"}, "pitch": "1", "current": oz.s(amp)})


def probe(p, name, at, comp, field="e"):
    return p.output(name, {"type": "field_probe", "field": field, "component": comp, "position": oz.pt(*at)})
