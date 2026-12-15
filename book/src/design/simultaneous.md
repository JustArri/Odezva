# Solving excitations together

A setup normally runs each terminal (each plane wave, each port mode, each
source) alone and builds S-parameters from the runs. A setup can instead
drive several terminals **together, in one run**: each with its own
amplitude and delay, on its own excitation's signal.

## What other tools do

- **CST** (Time Domain solver, "Simultaneous excitation"): an excitation
  list where each port mode has an amplitude, a time shift or a phase at a
  reference frequency (t = φ/(2πf<sub>ref</sub>)), and a signal. A
  simultaneous run gives no S-parameters; it gives F-parameters (spectra
  normalized to a reference signal) and active S-parameters
  S<sub>i</sub> = Σ<sub>j</sub> S<sub>ij</sub> a<sub>j</sub>/a<sub>i</sub>. Its "Combine results" sums sequential runs
  linearly instead, which only holds for linear structures.
- **HFSS** "Edit sources" is that linear superposition of solved ports.
- **Meep** and circuit simulators drive all their sources at once; a run
  is always "simultaneous", and S-parameters need one run per port.

The linear combination of separate runs is post-processing and cannot
model a nonlinear or time-varying structure; a real joint run can. That
joint run is what this feature is.

## The setup

```
setup { solver, settings?, excitations?, simultaneous?, diagnostics? }

simultaneous { drives: [Drive], reference_signal? }
Drive { excitation, mode?, amplitude?, delay? }
```

- `amplitude` is dimensionless, 1 by default; negative values flip the
  drive.
- `delay` is a time in the project's unit, 0 by default and not negative.
  The drive is zero before it.
- `reference_signal` is the signal the run's spectra are divided by; by
  default the first drive's excitation's signal.
- `excitations` and `simultaneous` together are a `conflict`. No drives is
  `invalid_reference`, a mode the excitation does not have `out_of_range`,
  and a terminal driven twice a `conflict`. Driven excitations and the
  reference signal cannot be deleted while the setup uses them.

## Where we differ from CST

- **Delay, not phase.** A time-domain run has a time shift; a phase only
  means a time shift at one frequency, which CST converts anyway. A delay
  is exact at every frequency and also fits pulses that are not
  narrow-band. A phase input in the GUI may come later as a converter.
- **One reference signal for spectra.** Outputs keep their usual meaning,
  "spectrum divided by the signal's", with one named signal. With drives
  on different signals this is CST's F-parameter normalization.
- **Active S-parameters, measured.** An S-matrix needs each port driven
  alone, so a joint run gives an S-parameter output's **active
  S-parameters** instead: for each listed port mode the run drives, its
  outgoing wave over its own incident one, Sᵢ = bᵢ/aᵢ, with the impedance
  it sees, Zᵢ = Z<sub>ref,i</sub>(1 + Sᵢ)/(1 − Sᵢ). Like CST's, they are measured in the run,
  so they also hold for nonlinear structures at the drive level used,
  where Σⱼ Sᵢⱼaⱼ/aᵢ from single runs would not. With them come the
  **F-parameters** of every listed port mode, driven or not: its incident
  and outgoing waves over the reference signal's spectrum, as CST gives
  them. A port the run does not drive has outgoing F-parameters only, the
  waves it receives; with one plane wave as the drive, these are what each
  port picks up. The model does not ask the setup to excite every port.
- **Sources join in.** Ideal voltage and current sources are drives like
  ports, so a bias network in the field is a joint run of a DC source and
  an RF port. A [diode's own bias](diodes.md#why-on-the-diode) stays the
  simpler choice when one operating point is all that is needed.

## Results

- Outputs and diagnostics of a joint run have `terminal: null`.
- **Port waves** (`active_s_parameters`), for each S-parameter output:
  `terminals` (the listed port modes), `reference_impedances`,
  `frequencies`, the F-parameters `incident` and `outgoing` (complex,
  `[frequency, terminal]`, √(W/m²) in 1D), `driven` (the indices of the
  driven terminals), and their `values` and `impedances` (complex,
  `[frequency, driven]`). Each port's V and I come from its waves against
  its own wave impedance η, V = √η(a + b) and I = (a − b)/√η. The waves are
  then referred to its reference impedance R: (V ± R I)/(2√R). A port
  terminated in η but referred to R ≠ η thus has an incident wave even
  when it is not driven. A drive of amplitude 0 counts as not driven.
- The **energy balance** counts what every drive brings in: ½|a|² per wave
  and ½ Re(V I\*) per source, each divided by the reference signal's
  spectrum. Its efficiencies count the driven ports' exits together as
  what came back.
- The **port signals** and **excitation** diagnostics name one drive's
  arrays as before (`incident`, `amplitude`, `spectrum`) and add the
  terminal for several (`incident.e0m0`, `incident.e1m1`).

## In the 1D FDTD

All drives must lie along one polarization axis: a 1D run holds one. A
wave or port at 180° to the first drive drives with the opposite sign; a
drive across the axis fails the run with both angles named. Each plane
corrects its own cells; the elements take every driven sheet's source.
The run lasts until the latest drive's signal has ended, plus the usual
decay.

## Tests

- Two ports around a slab: the joint run's probe spectrum equals the sum
  of the two single runs, the second scaled by ½ and delayed by 0.2 ns.
  The balance takes in ½(1 + ¼) and closes.
- With a diode between two strong waves, the joint run differs from the
  sum of the single runs; without it, it does not.
- A voltage and a current source driven together close the balance per
  frequency and in total.
- Ports across each other fail the run; a port at 180° equals one at 0°
  with amplitude −1.
- The model's checks, the delay's unit, the missing capability, and the
  references that block deletion.
- Active S-parameters of a joint run with p2 at −½ and 0.2 ns later equal
  Σⱼ Sᵢⱼaⱼ/aᵢ from the single runs' S-matrix, and their impedances give
  them back. With p1 referred to 50 Ω its active impedance is unchanged
  and its S follows from it.
- F-parameters: with p1 alone at amplitude 2 and p2 listed, a₁ = 2, a₂ = 0
  and b is twice the S-matrix's first column; with both driven, a is the drive
  vector and b = S a.

## Later

- Active S-parameters from the linear combination of single runs, for a
  setup without a joint run.
- A linear "combine results" post-processing step over finished jobs.
- Two polarizations in one 1D run (two independent field sets).
