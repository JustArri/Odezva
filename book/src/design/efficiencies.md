# Efficiencies

Status: implemented in the 1D FDTD (2026-12-15); since in the 2D and 3D FDTD and on the 3D GPU too (see each solver's [capabilities](../solvers/capabilities.md)).

How much of what a port brings in leaves as radiation, as CST reports for
each excited port: the **radiation efficiency** (radiated / accepted) and
the **total efficiency** (radiated / incident). They come with the
[energy balance](../project/outputs.md#energy-balance) of every run a port
mode drives, so they need no output of their own.

## Per frequency

From the balance's rows of the run, as fractions:

- **incident**: what the excited port mode brings in, ½|a|²;
- **reflected**: what comes back to that same mode, its own port row;
- **accepted** = incident − reflected;
- **radiated**: what leaves through open faces without a port, the sum of
  the face rows. Power into other ports is not radiated: it is delivered
  to them, as in CST.

```
radiation_efficiency = radiated / accepted
total_efficiency     = radiated / incident = radiation_efficiency · (1 − |S_jj|²)
```

- Both are `[frequencies]`, dimensionless (1 is 100 %), in the balance as
  `radiation_efficiency` and `total_efficiency`.
- Plane-wave runs have none: nothing is accepted from a port.
- Where a port accepts almost nothing (below 10⁻¹² of the incident), the
  radiation efficiency is 0 rather than a ratio of noise.
- Losses lower both: absorbed power is accepted but not radiated.

## Over the whole run

Time-domain runs add both to the totals, from the energies:

```
accepted             = injected − reflected + modulation
radiation_efficiency = radiated / accepted
total_efficiency     = radiated / injected
```

A time-varying material or element gives energy to the field (or takes
it), which counts as accepted, so the radiation efficiency stays at most
1 when nothing is gained. The total efficiency can then exceed 1, when the
modulation gives more than it takes. Per frequency the efficiencies of
time-varying runs move energy between frequencies like the rest of the
balance, so only the totals hold for them.

## In the GUI

The energy balance view of a port run shows both efficiencies in a second
chart, in %, and the totals table lists them.

## Checks

- A matched discrete port (R = η₀/2) in an empty line radiates everything:
  both efficiencies are 1.
- A 50 Ω discrete port in an empty line: radiation efficiency 1, total
  efficiency 1 − |S₁₁|².
- A lossy slab in front of a waveguide port, open behind: the radiation
  efficiency is what passes the slab over what enters it.
- A run between two waveguide ports radiates nothing: both are 0.
