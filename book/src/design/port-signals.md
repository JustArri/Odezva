# Port signals

S-parameters and F-parameters are spectra divided by the excitation
signal's: transfer functions, which describe a linear structure whatever
the pulse. A **nonlinear** run, such as a diode, or a time-varying one,
sends power to frequencies the signal does not have: DC from a detector,
harmonics from a multiplier, sidebands from a modulator. Divided by the
signal's spectrum, those are noise over near-zero. They need the waves as
they are: over time, and their **absolute spectra**.

## What other tools do

- **CST** keeps every port's incident and outgoing time signals (i1,
  o2,1 and so on) and shows their spectra normalized to the reference
  signal. An absolute spectrum is a post-processing template ("FFT" of a
  1D result) applied to a port signal, and harmonic powers come from that.
- **HFSS** (frequency domain) has no time signals. Nonlinear circuits go to
  a harmonic-balance circuit simulator with the field solution as an
  S-parameter block.
- **openEMS** writes each port's voltage and current over time to files.
  The user's scripts transform them, absolute by default.
- **Meep** gives the absolute DFT of a flux or mode monitor, which the user
  divides by a normalization run for transfer functions.

## The output

```
port_signals { ports?, band? }
```

- `ports`: the port modes listed, as S-parameters' (absent means every
  port). Waveguide and discrete ports both work.
- `band`: the absolute spectra's band, as a probe's. Absent means the
  frequencies of interest. A band from 0 holds DC. A band past the
  frequencies of interest makes the mesh finer, as a probe band does.

Each run gives one result: one per terminal when they run one at a time,
or one for the whole joint run.

```
PortSignals {
  terminals, reference_impedances,
  start, step,
  incident, outgoing          [time, terminal], real, √(W/m²) in 1D
  frequencies                 [frequency], Hz
  incident_spectrum, outgoing_spectrum
                              [frequency, terminal], complex, √(W/m²)·s
}
```

The waves are **power waves referred to each port's reference
impedance**, as the F-parameters are: a = (V + R I)/(2√R) and
b = (V − R I)/(2√R), with V and I the port's voltage and current. They
come from the waves against the port's own wave impedance by the same
real combination at every step. A port no drive feeds has a = 0, unless a
reference impedance other than its own makes it see part of its own
outgoing wave.

The spectra are the Fourier transform X(f) = Σ x(t) e^{−j2πft} Δt over
the run, as a probe band's are. A tone of amplitude A lasting T gives
|X| ≈ A T/2 at its frequency, so its amplitude is 2|X|/T, and ½(2|X|/T)²
its mean power density. A wave that dies out within the run gives its
energy spectrum: ∫|b(t)|² dt = 2∫₀^∞ |B(f)|² df.

The result carries that density too, as `incident_energy` and
`outgoing_energy`, 2|A(f)|² and 2|B(f)|² in J/(m²·Hz) in 1D. They are the
**energy spectra per frequency** of a time-varying or nonlinear run, whose
power balance does not hold frequency by frequency: they say how much
energy each port took away near each frequency, sidebands and harmonics
included, and integrated over a band that covers the signal they give each
wave's energy (Parseval). The GUI plots them under the absolute spectra, in dB under the largest by default so sidebands stand out,
with each wave's energy within the band. A combination recomputes them from
its combined spectra.

## Where we differ

- One output holds every listed port, incident and outgoing, over time and
  frequency, so a script gets a nonlinear run's network view in one result.
  CST spreads it over a signal per port pair and a post-processing step.
- The waves are referred to the **reference impedance**, not the port
  line's own, so a 50 Ω port reads as a 50 Ω instrument would.
- The waves are taken **at the port**, not at the reference plane: moving
  a plane is a phase on a spectrum, but on a time signal it would need
  values before the run started. The reference plane is for network
  parameters.
- No normalized spectra here: F-parameters and S-parameters are those.

## Combining

A combination sums the port signals as it sums probes: the time signals
delayed and scaled, and the absolute spectra by A e^{−j2πfτ}. A nonlinear
structure cannot be combined at all.

## Tests

- An empty line: the unit wave enters at p1 with a peak of 1 √(W/m²), p1
  sends nothing back, and p2 receives it L/c later at the same height;
  B₂ = A₁ e^{−j2πfL/c} within 2 % of the peak at 60 cells per wavelength.
- p1 referred to 50 Ω in front of a slab: √R (A + B) equals an E probe's
  absolute spectrum at the port to 0.2 %, and the 377 Ω line reflects
  about 77 % against 50 Ω.
- A 3 GHz tone burst through a diode sheet: at DC and at 6 GHz, B₂ is more
  than 20 times larger, relative to 3 GHz, than through a resistive sheet.
- A combination of two runs gives the joint run's absolute spectra to
  0.3 %.

## TDR

The waves give each driven port's [TDR](tdr.md) impedance profile too.

## Later

- Voltage and current signals of discrete ports, as CST's discrete port
  monitors.
- Power spectra per port, and harmonic tables at the multiples of a tone.
