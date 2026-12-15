# Scripting the API

Everything the GUI does is plain HTTP and JSON. Each service documents its
API at `/api/docs` (interactive) and `/api/openapi.json`.

## A complete run in Python

This builds the dielectric slab from [Getting started](getting-started.md),
runs it and reads the S-parameters. It needs only `requests` and `numpy`.

```python
import io, time
import numpy as np
import requests

EDITOR = "http://localhost:8081/api"
RUNTIME = "http://localhost:8082/api"

def post(url, body=None):
    response = requests.post(url, json=body)
    response.raise_for_status()
    return response.json() if response.content else None

# A project in mm and GHz from 1 to 10 GHz.
project = post(f"{EDITOR}/projects", {
    "name": "Dielectric slab",
    "frequencies_of_interest": {"start": "1", "end": "10"},
})
p = f"{EDITOR}/projects/{project['id']}"

post(f"{p}/parameters", {"name": "d", "expression": "10"})
glass = post(f"{p}/materials", {
    "name": "glass",
    "preview_color": {"type": "rgb", "r": "0.306", "g": "0.475", "b": "0.655"},
    "kind": {"type": "normal", "epsilon_r": "4", "mu_r": "1", "sigma": "0", "sigma_m": "0"},
})["id"]

for name, material, start, end in [
    ("air", 0, "0", "30"),
    ("slab", glass, "30", "30 + d"),
    ("air 2", 0, "30 + d", "70"),
]:
    post(f"{p}/geometry", {"name": name, "material": material,
                          "shape": {"type": "box", "min": {"z": start}, "max": {"z": end}}})

mode = {"type": "tem", "polarization": {"angle": "0"}}
for name, face in [("port 1", "z_min"), ("port 2", "z_max")]:
    post(f"{p}/excitations", {"name": name, "signal": None,
                              "kind": {"type": "port", "face": face, "modes": [mode]}})
s_output = post(f"{p}/outputs", {"name": "S", "kind": {"type": "s_parameters"}})["id"]
setup = post(f"{p}/setups", {"name": "td", "setup": {
    "solver": "fdtd_1d",
    "settings": {"cells_per_wavelength": "20", "min_cell_size": "0.01"},
}})["id"]

# Ask the job service what its solver would refuse, before running.
spec = requests.get(f"{p}/setups/{setup}/job-spec").json()
print(post(f"{RUNTIME}/jobs/check", spec))   # [] when it accepts the job

# Check before running: every issue names its target and field.
model = post(f"{p}/model/update")
print(model["issues"], model["setup_issues"])

# The editor hands out the spec; the job service runs it.
job = post(f"{RUNTIME}/jobs", spec)

while job["state"]["type"] in ("queued", "running"):
    time.sleep(0.5)
    job = requests.get(f"{RUNTIME}/jobs/{job['id']}").json()
print(job["state"])

def dataset(name):
    url = f"{RUNTIME}/jobs/{job['id']}/results/{s_output}/{name}"
    response = requests.get(url, headers={"Accept": "application/x-npy"})
    response.raise_for_status()
    return np.load(io.BytesIO(response.content))

f = dataset("frequencies")      # Hz
s = dataset("values")           # complex, [frequency, i, j]
print(f"|S21| at {f[500] / 1e9:.2f} GHz: {abs(s[500, 1, 0]):.3f}")
```

Look up exact request and response shapes in `/api/docs`; the
[results index](results.md#datasets) lists every dataset of a job.

## Following changes

Both services stream events at `/api/events` (server-sent events). A script
can watch a job's progress there instead of polling, or watch a project for
edits made by others.

## Without the editor

A job spec is a project file plus a setup id, so a script can run a saved
project directly:

```python
import json
spec = {"project": json.load(open("project.json")), "setup": 0}
job = post(f"{RUNTIME}/jobs", spec)
```
