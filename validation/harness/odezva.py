"""A thin client for the Odezva editor and job service, for the validation cases.

Projects are built through the editor's HTTP API, saved under
`Claude tests/Validation`, and run on the job service from the editor's job
spec. Raw results are kept under `validation/results/<case>/`.
"""

import io
import json
import os
import subprocess
import time
from pathlib import Path

import numpy as np
import requests

EDITOR = os.environ.get("ODEZVA_EDITOR", "http://127.0.0.1:8094/api")
RUNTIME = os.environ.get("ODEZVA_RUNTIME", "http://127.0.0.1:8095/api")
FOLDER = "Claude tests/Validation"
ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "results"


class ApiError(RuntimeError):
    pass


def _check(r):
    if r.status_code >= 400:
        raise ApiError(f"{r.request.method} {r.url}: {r.status_code} {r.text[:2000]}")
    return r.json() if r.content else None


def post(url, body=None):
    return _check(requests.post(url, json=body))


def get(url, **kw):
    return _check(requests.get(url, **kw))


def patch(url, body):
    return _check(requests.patch(url, json=body))


def put(url, body):
    return _check(requests.put(url, json=body))


def commit():
    try:
        return subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, text=True).strip()
    except Exception:
        return "unknown"


def s(v):
    """An expression from a number or a string."""
    if isinstance(v, str):
        return v
    return repr(float(v)) if not float(v).is_integer() else str(int(v)) if abs(v) < 1e15 else repr(float(v))


def pt(*xyz, axes="xyz"):
    return {a: s(v) for a, v in zip(axes, xyz)}


class Project:
    def __init__(self, name, dimension="three", f=(1, 10), units=None, folder=FOLDER):
        if folder not in get(f"{EDITOR}/project-folders"):
            post(f"{EDITOR}/project-folders", {"path": folder})
        # A rerun replaces this case's earlier project of the same name.
        for old in get(f"{EDITOR}/saved-projects"):
            if old.get("folder") == folder and old["name"] == name:
                requests.delete(f"{EDITOR}/projects/{old['id']}")
                requests.delete(f"{EDITOR}/saved-projects/{old['id']}")
        body = {"name": name, "dimension": dimension, "folder": folder,
                "frequencies_of_interest": {"start": s(f[0]), "end": s(f[1])}}
        if units:
            body["units"] = units
        self.info = post(f"{EDITOR}/projects", body)
        self.id = self.info["id"]
        self.url = f"{EDITOR}/projects/{self.id}"
        self.name = name

    # Library and structure.

    def material(self, name, **kind):
        kind.setdefault("type", "normal")
        if kind["type"] == "normal":
            for k, d in (("epsilon_r", "1"), ("mu_r", "1"), ("sigma", "0"), ("sigma_m", "0")):
                kind[k] = s(kind.get(k, d))
        else:
            for k in ("sigma", "mu_r"):
                if k in kind:
                    kind[k] = s(kind[k])
        return post(f"{self.url}/materials", {"name": name, "kind": kind})["id"]

    def domain(self, boundaries=None, padding=None, background=None):
        body = {}
        faces = ["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"]
        dim = self.get()["domain"]["dimension"]
        if dim == "one":
            faces = ["z_min", "z_max"]
        elif dim == "two":
            faces = ["x_min", "x_max", "z_min", "z_max"]
        if boundaries is not None:
            b = boundaries if isinstance(boundaries, dict) else {f: boundaries for f in faces}
            full = {f: "open" for f in faces}
            full.update(b)
            body["boundaries"] = full
        if padding is not None:
            p = padding if isinstance(padding, dict) else {f: padding for f in faces}
            full = {f: "0" for f in faces}
            full.update({k: s(v) for k, v in p.items()})
            body["padding"] = full
        if background is not None:
            body["background"] = background
        return patch(f"{self.url}/domain", body)

    def node(self, body):
        return post(f"{self.url}/geometry", body)["id"]

    def obj(self, name, shape, material, parent=None, transform=None):
        body = {"kind": "object", "name": name, "material": material, "shape": shape}
        if parent is not None:
            body["parent"] = parent
        if transform:
            body["transform"] = transform
        return self.node(body)

    def group(self, name, parent=None, transform=None):
        body = {"kind": "group", "name": name}
        if parent is not None:
            body["parent"] = parent
        if transform:
            body["transform"] = transform
        return self.node(body)

    def box(self, name, lo, hi, material, **kw):
        axes = {"one": "z", "two": "xz", "three": "xyz"}[self.dim]
        return self.obj(name, {"type": "box", "min": pt(*lo, axes=axes), "max": pt(*hi, axes=axes)}, material, **kw)

    def signal(self, name, kind):
        return post(f"{self.url}/signals", {"name": name, "kind": kind})["id"]

    def excitation(self, name, kind, signal=None):
        return post(f"{self.url}/excitations", {"name": name, "signal": signal, "kind": kind})["id"]

    def element(self, name, body):
        body = dict(body, name=name)
        return post(f"{self.url}/elements", body)["id"]

    def output(self, name, kind):
        return post(f"{self.url}/outputs", {"name": name, "kind": kind})["id"]

    def setup(self, name, solver, settings=None, **extra):
        st = {}
        for k, v in (settings or {}).items():
            st[k] = {"choice": v[1]} if isinstance(v, tuple) else s(v)
        body = {"name": name, "setup": dict({"solver": solver, "settings": st}, **extra)}
        return post(f"{self.url}/setups", body)["id"]

    @property
    def dim(self):
        if not hasattr(self, "_dim"):
            self._dim = self.get()["domain"]["dimension"]
        return self._dim

    def get(self):
        return get(self.url)

    def update(self):
        return post(f"{self.url}/model/update")

    def save(self):
        return post(f"{self.url}/save")

    def job_spec(self, setup):
        return get(f"{self.url}/setups/{setup}/job-spec")


class Job:
    def __init__(self, job):
        self.job = job
        self.id = job["id"]

    @classmethod
    def submit(cls, spec):
        issues = post(f"{RUNTIME}/jobs/check", spec)
        if issues:
            raise ApiError(f"job refused: {json.dumps(issues)[:3000]}")
        return cls(post(f"{RUNTIME}/jobs", spec))

    def wait(self, poll=1.0, timeout=3600):
        t0 = time.time()
        while self.job["state"]["type"] in ("queued", "running"):
            if time.time() - t0 > timeout:
                post(f"{RUNTIME}/jobs/{self.id}/cancel")
                raise ApiError(f"job {self.id} timed out")
            time.sleep(poll)
            self.job = get(f"{RUNTIME}/jobs/{self.id}")
        if self.job["state"]["type"] != "finished":
            raise ApiError(f"job {self.id} ended {json.dumps(self.job['state'])[:3000]}")
        return self

    def results(self):
        return get(f"{RUNTIME}/jobs/{self.id}/results")

    def data(self, output, name):
        r = requests.get(f"{RUNTIME}/jobs/{self.id}/results/{output}/{name}", headers={"Accept": "application/x-npy"})
        if r.status_code >= 400:
            raise ApiError(f"{r.url}: {r.status_code} {r.text[:500]}")
        return np.load(io.BytesIO(r.content))

    def resonances(self, output, **q):
        return get(f"{RUNTIME}/jobs/{self.id}/results/{output}/resonances", params=q)

    def network(self, output, **q):
        r = requests.get(f"{RUNTIME}/jobs/{self.id}/results/{output}/network", params=q,
                         headers={"Accept": "application/x-npy"})
        if r.status_code >= 400:
            raise ApiError(f"{r.url}: {r.status_code} {r.text[:500]}")
        return np.load(io.BytesIO(r.content))

    def diagnostic(self, diag, dataset):
        r = requests.get(f"{RUNTIME}/jobs/{self.id}/diagnostics/{diag}/{dataset}", headers={"Accept": "application/x-npy"})
        if r.status_code >= 400:
            raise ApiError(f"{r.url}: {r.status_code} {r.text[:500]}")
        return np.load(io.BytesIO(r.content))

    @property
    def runtime_s(self):
        st = self.job.get("state", {})
        for a, b in (("started", "ended"), ("started_at", "ended_at")):
            if a in st and b in st:
                return None
        return self.job.get("elapsed") or self.job.get("duration")


def run(project, setup, timeout=3600):
    spec = project.job_spec(setup)
    t0 = time.time()
    job = Job.submit(spec).wait(timeout=timeout)
    job.wall = time.time() - t0
    return job


def mesh(project, setup):
    return post(f"{RUNTIME}/jobs/mesh", project.job_spec(setup))


def port_modes(project, setup):
    return post(f"{RUNTIME}/jobs/port-modes", project.job_spec(setup))


def save_result(case, result, raw=None):
    """Write `results/<case>/result.json` (and any raw arrays as .npz)."""
    d = RESULTS / case
    d.mkdir(parents=True, exist_ok=True)
    result = dict(result, id=case.split("_")[0], commit=commit())
    (d / "result.json").write_text(json.dumps(result, indent=2, default=_jsonable))
    if raw:
        np.savez_compressed(d / "raw.npz", **raw)
    return result


def _jsonable(o):
    if isinstance(o, (np.floating, np.integer)):
        return o.item()
    if isinstance(o, np.ndarray):
        return o.tolist()
    if isinstance(o, complex):
        return [o.real, o.imag]
    raise TypeError(type(o))


def observed_order(h, err):
    """Least-squares slope of log|err| over log h."""
    h, err = np.asarray(h, float), np.abs(np.asarray(err, float))
    ok = err > 0
    if ok.sum() < 2:
        return float("nan")
    return float(np.polyfit(np.log(h[ok]), np.log(err[ok]), 1)[0])


def richardson(h, v):
    """Extrapolated value and order from the three finest levels (h decreasing)."""
    h, v = np.asarray(h, float), np.asarray(v, float)
    if len(v) < 3:
        return float("nan"), float("nan")
    (h1, h2, h3), (v1, v2, v3) = h[-3:], v[-3:]
    r = h1 / h2
    d1, d2 = v1 - v2, v2 - v3
    if d1 == 0 or d2 == 0 or d1 / d2 <= 0:
        return float("nan"), float("nan")
    p = np.log(d1 / d2) / np.log(r)
    return float(v3 - d2 / (r**p - 1)), float(p)
