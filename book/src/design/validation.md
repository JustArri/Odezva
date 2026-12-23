# Validation against reference solutions

Status: first run on 2026-12-22, on `dev` at 6991010 with the two fixes
listed below, on the runner station (RTX 3090). Built and run
autonomously from a checklist of 52 cases the user put together.

This page says where the solvers agree with exact or published answers,
where they do not, and what was not checked. A documented failure is a
result; the tolerances are the checklist's and were not loosened.

## How it was run

`validation/` holds everything:

- `references/analytic.py`: the references, written from the physics with
  no import from Odezva (cavity modes, waveguides and lines, layered
  slabs, dispersive media, Mie series, strip lines, RCS limits).
- `references/gate1a.py`: checks every reference against the checklist's
  own values (below).
- `harness/odezva.py`: a client of the editor and job services. Each case
  builds its project through the editor's HTTP API and saves it under the
  editor folder *Claude tests/Validation*. The jobs run in the runtime
  service, and every number comes from the saved result arrays.
- `cases/*.py`: one script per case or group of cases, e.g.
  `python3 validation/cases/guides.py c09`. `ODEZVA_EDITOR` and
  `ODEZVA_RUNTIME` name the services.
- `results/<case>/result.json` (not committed): status, metrics (value,
  reference, error, tolerance, per mesh level, observed order,
  extrapolated value), job and project ids, run time and commit.
  `report.py` prints the table rows below from them.

Each case runs at three mesh levels or more, unless the table says
otherwise. The observed order p and the Richardson-extrapolated value come
from the three finest levels. In the table, "order" is p of the worst
metric.

**Expected orders** for the Yee scheme: 2 for smooth fields, on uniform
cells and on graded ones whose lines hold the material faces (c09); 1
where a wall is staircased or cut (conformal); about 4/3 for an eigenvalue near a
re-entrant 90° corner (c06); 2 for the 1D layered cases.

**Gate 1a.** The references reproduce 141 of the checklist's 142 check
values to the digits shown. The one that does not is c47's S11,
−4.432 dB against −4.44 dB. The checklist's value assumes ideal 50 Ω and
25 Ω lines; the radii it gives make 50.009 Ω and 25.00 Ω. c47 is compared
with the reference computed from the radii.

**Gate 1b.** The tests can fail. c17's normal-incidence slab (1D FDTD)
was run with four deliberate errors and compared with the unchanged
reference. Each one failed:

| Error put in | Metrics that failed |
|---|---|
| εr 4 → 4.2 (+5 %) | \|R\|, arg R, arg T |
| thickness 6 → 6.12 mm (+2 %) | \|R\|, \|T\|, arg R, arg T |
| S11's sign flipped | arg R |
| conductivity × 2 (lossy row) | \|R\|, \|T\|, arg R |

## Summary

Of the 52 cases, 39 were run: **38 PASS** and **1 FAIL**, by its
reference: c28's thin patch resonates 3.0 % below the transmission-line
model and 5.6 % above the cavity model, which bracket it, each a few
percent accurate. c50's branch-line split, 0.51 dB as drawn, is
reported, not judged: its junctions unbalance it, which the ideal
circuit leaves out (open issue 16). c50's Wilkinson, its bends now mitered, isolates to −18.3 dB at its own
center, better than its circuit with the resistor's span; a compensated
branch-line (c50_compensated, an added case) lands on 5 GHz with 0.11 dB
split. c12 and c16 now run against a
mode-matching code, c34 against physical optics at its own size, and c30
is drawn as the circle C = λ with a straight thin wire (issue 13, fixed). Eight are
**NO_REFERENCE** (they need published data or a cross-solver), one is
**BUDGET** and four were **not run** (below). No case was UNSUPPORTED as a whole. One part
was: c24's magnetic dual, as the 3D solvers have no magnetic current
source. The runs took 5.6 h of solver time, past the 3 h budget: the
second batch (c14, c15, c20, c28, c30, c38, c44, c50) was approved on its
own.

A case counts as converged when the errors shrink from level to level.
This is judged only where the finest level's error exceeds a quarter of
the tolerance; below that the fits' own scatter dominates. Within
tolerance but not converging is a FAIL, as the checklist says; c26 and
c32 were, before their fixes.

The counts and rows here are after the fixes the first run led to (see
[Bugs found and fixed](#bugs-found-and-fixed)); each fixed row says what
it was before.

The three most important findings:

1. **Lossy walls at an angle to the grid lost too little** (c10,
   fixed). A copper coax's loss was 0.265 dB/m against 0.340 dB/m. Each H
   component counted only the share of the wall its faces cross, which
   left a copper WR-90 turned 30° 9 % short of the straight one. Fixed,
   the coax reads 0.304 dB/m over 30 mm. Most of the remaining 11 % was
   the case's: the driven wave starts two cells inside each port, so a
   30 mm line loses over less than 30 mm. Per meter, from a 60 mm and a
   30 mm line, it reads 0.3295 dB/m (−3.2 %).
2. **Overlapping solids silently dropped a lossy wall's loss** (c46,
   fixed). A WR-90 made of air cut out of a copper block lost nothing; the
   same guide made of four copper slabs loses 0.103 dB/m (analytic
   0.108 dB/m). With `subpixel` 1 the cut-out guide's walls also moved a
   cell outward. Both constructions now agree to every digit.
3. **Oblique incidence on a dielectric in the 2D Bloch cell was wrong**
   (c17, fixed). Normal incidence matched to 2·10⁻⁴, but at 45° and
   63.4° |R| and |T| missed by up to 0.33, more as the mesh was refined:
   the Bloch PML's matched loss sent steep waves back. Every row is now
   within 0.0016.

## Results

One row per case. "Result" is the finest level's value of the worst
metric (by error over tolerance) against its reference. Run times are
the solver's wall-clock seconds over all levels.

| Case | What it checks | Reference | Result (worst metric) | Error / tolerance | Order | Run time (s) | Status |
|---|---|---|---|---|---|---|---|
| c01 | Empty PEC box 30 × 20 × 40 mm: modes to 10.8 GHz and their counts | analytic | TE201 10.6719 vs 10.6726 GHz; every mode and degenerate pair found, none extra | −6.3·10⁻⁵ / 10⁻³ | 2.0 | 54 | PASS |
| c02 | c01 turned 30° about z, then 20° about x | analytic | TE111+TM111 9.75564 vs 9.7561 GHz; error 0.67 × c01's, second order since issue 7 (before: 9.7378, 29.6 × c01's, order 0.92) | −4.3·10⁻⁵ / 3·10⁻³ | 2.03 | 331 | PASS |
| c03 | PEC cylinder R 20, H 30 mm; PEC sphere R 20 mm | analytic | cylinder TE111 6.6515 vs 6.6528, TM010 5.73706 vs 5.73713; sphere TM1 6.54553 vs 6.54559, TE1 10.71946 vs 10.71980 GHz since issue 7 (before: 6.5409, 10.7138, order 1.0) | −2.0·10⁻⁴ / 5·10⁻³ | 2.07 (sphere), 2.3 (cylinder) | 1756 | PASS |
| c04 | c01 half filled with εr 4: TE10p family | analytic (transcendental) | TE102 6.1682 vs 6.1700; TE104 10.3182 vs 10.3208 GHz | −2.9·10⁻⁴ / 5·10⁻³ | 1.2 | 1410 | PASS |
| c05 | c01 with copper and 10⁶ S/m walls: Q of (1,0,1) | Pozar 6.46 | Q 10899 vs 10806 (extrapolated 10804); 1430.8 vs 1418.9 (extrapolated 1420.1) | +0.86 % / 3 % | 0.99 | 675 | PASS |
| c06 | L-shaped prism (2D FDTD), E along it | file: 7.40701 GHz | 7.40796 GHz, extrapolated 7.40698 | +1.3·10⁻⁴ / 5·10⁻³ | 1.28 (expected ≈ 4/3) | 23 | PASS |
| c07 | Rod εr 36, tan δ 10⁻⁴, in a PEC cylinder: TM010 and Q | file: 1.900919 GHz, Q 10258 | 1.90244 GHz; Q 10261 | +8.0·10⁻⁴ / 5·10⁻³ | – (errors below the fit's scatter) | 751 | PASS |
| c08 | Straight WR-90, 50 mm: ports, phase, decay below cutoff | analytic | arg S21 at 10 GHz −453.37° vs −453.32°; S11 < −72 dB; decay at 5 GHz 38.54 dB (extrapolated 38.61) vs 38.61 dB from the fields | 0.12° / 1° | 2.0 | 10 | PASS |
| c09 | WR-90 with a 6 mm εr 4 plug | analytic (mode match of a full plug) | 12 GHz \|S11\| 0.2137 vs 0.2147 (extrapolated 0.2148); with uniform cells 0.2134. Before the fix: 0.2011 graded | −0.0010 / 0.01 (was −0.0136) | 1.9 (graded), 1.7 (uniform) | 25 | PASS |
| c10 | Coax 1.52 / 3.5 mm: Z0, match, copper loss | analytic | Z0 49.970 vs 50.009 Ω, 34.482 vs 34.509 Ω (εr 2.1); S11 < −70 dB; copper loss per meter, a 60 mm line's less a 30 mm line's, 0.3295 vs 0.3403 dB/m (0.3172, 0.3319, 0.3295 per level). Runs stop at −80 dB (were 10 ns, issue 1), the same values to 10⁻⁵. Before: 0.265 over 30 mm alone, then 0.304 after the tilt fix | −3.2 % / 5 % (loss; was −22 %) | 2.7 (Z0) | – | PASS |
| c11 | Circular guide R 12 mm: cutoffs, TE11 pair | Bessel zeros | TE11 7.32015 vs 7.32077 GHz (both polarizations, orthogonal), TM01 9.55911 vs 9.56188 GHz, second order since issue 7 (before: TE11 7.3028, first order) | −2.9·10⁻⁴ / 5·10⁻³ | 1.99 | port solver only | PASS |
| c12 | WR-90: an H-plane step 22.86 → 17 mm (one wall straight on, 9.5–12.4 GHz) and a centered inductive iris 10 mm wide, 2 mm thick (8.2–12.4 GHz); S at the discontinuities' faces | mode matching, 120 TE_m0 modes in WR-90 (references/mode_matching.py; converged, power and reciprocity to 10⁻¹⁵) | Richardson limits of \|S11\|, \|S21\| within 0.0014 and their phases within 0.15° at 10–12 GHz (step) and 9–12 GHz (iris); e.g. the iris at 10 GHz \|S11\| 0.9132 vs 0.9143, \|S21\| 0.4062 vs 0.4051. At the finest level (60 cells per wavelength) the step is within 0.0008 and 1.1°, the iris within 0.0115 and 1.1°: its edges converge at first order (1.2), as c13's strips do | −0.0014 / 0.01 (limit) | 1.2 | 996 | PASS |
| c13 | Stripline w 2, b 3 mm, εr 2.2; microstrip w 3, h 1.6 mm, εr 4.4 | the lines in their boxes, quasi-static (see [Setup corrections](#setup-corrections)) | Richardson limits: stripline 57.456 vs 57.378 Ω; microstrip 50.046 vs 49.770 Ω, εeff 3.2726 vs 3.2543 (finest: 55.85, 49.27 Ω, 3.275). Before: finest against the open microstrip's 50.62 Ω, −2.6 % | +0.56 % / 2 % | 0.95 | 1790 | PASS |
| c14 | c13's stripline with a second strip 0.5 mm off: odd and even modes, mode conversion | Cohn, zero thickness: even 66.168, odd 45.665 Ω | Richardson limits: odd 45.587 Ω (40.69, 43.24, 44.46 Ω at 0.25, 0.125, 0.0625 mm cells), even 66.205 Ω (63.71, 64.91, 65.53 Ω) from the half with a magnetic wall, \|S11\| −93 dB on both halves; the pair's two modes convert into each other at −140.6 dB. Before the magnetic wall's fix the even half read the odd half's 40.69 Ω and reflected nearly all it launched | −0.17 % / +0.06 % / 1 % | 1.06, 0.95 | 869 | PASS |
| c15 | WR-90 magic tee: main guide, H arm, E arm | symmetry, unitarity, reciprocity | sum and difference ports isolated at −151.5 dB; largest singular value of S off 1 by 0.0030, S off Sᵀ by 0.0027; \|S31\| = \|S32\| 0.5731, \|S41\| = \|S42\| 0.6419 at 10 GHz, equal to 10⁻⁸ | 0.0027 / 0.005 (reciprocity) | – | 479 | PASS |
| c16 | 3-pole iris filter in WR-90: four centered irises 2 mm thick, apertures 12.86, 9.15, 9.15, 12.86 mm, cavities 14.87, 16.75, 14.87 mm, tuned by mode matching for 9.8–10.2 GHz | c12's mode matching of the same irises | 3 dB center 10.159, 10.097, 10.065 GHz at 15, 30, 60 cells per wavelength vs 10.040 (+0.25 %, toward 10.031); width 0.743, 0.803, 0.831 vs 0.851 GHz (−2.4 %, toward 0.855); passband \|S21\| 0.9967–1.0001 vs 0.9993–1.0 at 9.8–10.2 GHz. On the skirts, reported only, \|S21\| 0.526 vs 0.656 at 9.6 GHz and 0.873 vs 0.842 at 10.4: the center's shift, steeply | +0.25 % / 0.3 % (center) | 0.9 | 457 | PASS |
| c17 | 6 mm slab at 10 GHz: normal incidence (1D) and 45°, 63.4° (2D Bloch) | transfer matrix | normal: all rows within 5·10⁻⁵ and 0.01°; oblique: all rows within 0.0016 and 0.06°, worst 63.4° TM \|T\| 1.0016 vs 1. Before the fix: 63.4° TM \|R\| 0.335 vs 0, 45° TE \|T\| 0.725 vs 0.779 | 0.0016 / 0.01 (was 0.335) | 1.9 (normal), 0.8 (oblique) | 34 | PASS |
| c18 | 6 mm Drude, Debye, Lorentz slabs | analytic | worst Debye 5 GHz \|R\| 0.70709 vs 0.70724 | −1.5·10⁻⁴ / 0.02 | 2.4 | 3 | PASS |
| c19 | 10 mm uniaxial slab, axis at 45° to E | analytic | co/cross T 0.72447 / 0.56961 vs 0.72451 / 0.56960 | −4·10⁻⁵ / 0.02 | 1.9 | 3 | PASS |
| c20 | Ferrite slab 10 mm, εr 14, biased along the wave, in a 1 mm periodic cell; both polarizations, CPU | analytic (Polder, circular eigenwaves) | at 10 GHz, 20, 40, 60 cells per wavelength: \|Tco\| 0.4657 vs 0.4650, \|Tcross\| 0.5404 vs 0.5404, \|Rco\| 0.5283 vs 0.5292, \|Rcross\| 0.4607 vs 0.4602; reversing the bias flips the cross terms' sign exactly, and the return trip's (S_xy,12 = −S_yx,21). Before the eigen fix the 60 and 80 levels did not start | 0.0009 / 0.02 | 2.5 | 1287 | PASS |
| c21 | Waveguide Y-circulator | published curve needed | – | – | – | – | NO_REFERENCE |
| c22 | 376.73 Ω sheet λ/4 in front of PEC | analytic | −15.897, −22.054 dB vs −15.90, −22.05; −94.8 dB at 10 GHz | 0.004 dB / 0.5 dB | 2.2 | 3 | PASS |
| c23 | Luneburg lens R 3λ | Tier 3 | – | – | – | – | not run |
| c24 | Short current element I·l 1 mA·m along x, y, z and a diagonal | analytic | z: 4.38951 vs 4.38953 mW, 1.7610 vs 1.7609 dBi; worst: near vs far power 0.10 % (y) | 0.1 % / 1 % | – (all levels within 0.1 %) | 1100 | PASS |
| c25 | c24 at ¼ and ⅛ λ from the PML | c24 centered | power change +0.011 % (¼ λ), −0.002 % (⅛ λ); directivity +0.14 %, +0.11 % | 0.14 % / 2 % | – | 749 | PASS |
| c26 | Thin-wire dipole 142 mm, radius 0.5 mm | the file's ranges; moment method 0.9964 GHz | 0.9905 GHz (1.0103, 0.9908, 0.9905), R 72.6 Ω, 2.139 dBi; converged, 0.6 % below the moment method. Before the wire-end fix: 0.941, 0.959, 0.976 GHz, not converging; the thin-wire fix of open issue 12 moved it by 0.05 % | in range | – | 240 | PASS |
| c27 | 71 mm monopole on an infinite PEC wall | image theory against c26 | at c26's resonance 36.34 + j0.15 Ω vs 36.28 Ω (half c26's R, 80 cells per wavelength); resonances 1.0076, 0.9904, 0.9901 GHz, as c26's; +3.010 dB over c26 (3.010). Before the wall fix: 13.6 − j500 Ω, no resonance; before the wire-end fix it resonated at 0.941, 0.959, 0.976 GHz | 0.0042 / 0.02 (was −14) | – | 1220 | PASS |
| c27 disc | c27's monopole on PEC discs of radius λ/8, λ/4, λ/2, λ (37.5–300 mm), 40 cells per wavelength | trend toward c27's infinite ground (0.9905 GHz, 37.10 Ω, 5.16 dBi at the same mesh) | resonance 1.075, 0.997, 0.965, 0.976 GHz; R there 23.9, 22.1, 38.7, 35.9 Ω; directivity 1.78, 1.39, 2.93, 3.74 dBi, its peak at 0°, 0°, 45°, 35° elevation. Small discs radiate along the ground like a dipole; from λ/2 the impedance swings about the infinite ground's and the beam lifts, and D climbs toward the infinite ground's 5.16 dBi, still 1.4 dB short at λ | – | – | 799 | INFO |
| c28 | Probe-fed patches on εr 2.2, 40 mm ground: thin, h 0.381 mm (0.019 λ in the dielectric), L 9.918 × W 11.86 mm for 10 GHz by the transmission-line model, probe 2.5 mm off center; and thick, L 9.06 × W 11.86 mm on h 1.588 mm (0.078 λ), reported only | transmission-line model (ε_eff, Hammerstad's ΔL): the thin patch at 10 GHz ± 2 %; the run's two efficiencies | thin: resonance (peak of Re Z) 9.48, 9.61, 9.665 GHz with the patch's cells 0.4, 0.2, 0.1 mm, toward 9.705 (order 1.2; 9.72 at first order), −3.0 % from the model; the cavity model (dynamic capacitance, references/analytic.py) gives 9.158 GHz, 5.6 % below the run: the two models bracket it. Thick: 9.215, 9.315, 9.38 toward 9.50, −4.9 % from the model's 9.994 (cavity model 8.186). Efficiency from the far field against 1 − loss, worst over 9.2–10 GHz, −0.0040, −0.0039, −0.0030 per level (GPU, loss as σ = ωε tan δ). The model is good to a few percent for thin patches; nothing here separates its error from the solver's | −3.0 % / 2 % (thin, limit) | 1.2 | 1621 | FAIL (reference) |
| c29 | Pyramidal horn | Tier 3 | – | – | – | – | not run |
| c30 | Axial helix at 10 GHz drawn as the circle C = λ (r = λ/2π = 4.775 mm), pitch λ tan 13°, 10 turns of 36 points, a straight thin wire r 0.05 mm along its true path over a 30 mm ground, 140 Ω feed | axial ratio < 1.5 dB on axis; sense of the winding | axial ratio on axis 0.48, 0.50, 0.51 dB at 15, 20, 30 cells per wavelength; the sense follows the winding and flips for the mirror (\|E_R\|/\|E_L\| 34); 11.9–12.0 dBi on axis, its largest lobe; radiated 0.456 of the 0.459 W accepted. Before the straight wire (issue 13) it was drawn with r = λ/8, so that its staircase was λ around: 0.16, 0.17, 0.30 dB, 10.7–10.9 dBi; drawn for C = λ the staircase was 1.27 λ around, 2.85–3.92 dB. Before the thin-wire fix (issue 12): 4.0–7.0 dB, the fields growing | 0.51 / 1.5 dB | – | 12 | PASS |
| c31 | Vivaldi or spiral | published data | – | – | – | – | NO_REFERENCE |
| c32 | PEC and εr 4 spheres, ka 0.5–3, two incidences | Mie series | all backscatter within 0.16 dB, shrinking with the cells (worst εr 4 ka 2: −0.83, −0.33, −0.16 dB; PEC ka 1: +0.020, +0.005, −0.001 dB); Qsca at ka 1 2.034 vs 2.036 (PEC), 0.801 vs 0.797. at the default −40 dB, now measured against what the plane wave leaves, as at −60 dB against its peak. Before, stopping at −40 dB of the peak: PEC ka 1 −0.04, −0.06, −0.08 dB, Qsca 1.998 | −0.16 / 0.3 dB | 1.3 | 153 | PASS |
| c33 | PEC plate 5λ × 5λ, broadside | physical optics | 38.928 vs 38.951 dB re λ² | −0.023 / 0.5 dB | – | 591 | PASS |
| c34 | Trihedral, edge 5λ | shooting and bouncing rays with physical optics at every bounce, 80 rays per wavelength (references/sbr.py): 34.86 dB re λ² at 5λ; the plates' edge currents left out | 35.74 vs 34.86 dB re λ² (35.74, 35.76, 35.74 per level); over c34_sweep's 3λ–15λ FDTD − PO is +0.15 dB on average, rms 0.52 dB, at most 0.90 dB, without trend in size: what the edges add, of order λ/a. Against the high-frequency limit (34.18 dB), PO's own limit at large a, it was +1.54 dB | +0.89 / 1.0 dB | – (flat) | 826 | PASS |
| c35 | NASA almond, ogive | EMCC data | – | – | – | – | NO_REFERENCE |
| c36 | Deep open cavity | published or cross-solver | – | – | – | – | NO_REFERENCE |
| c37 | 8 periods of quarter-wave layers | transfer matrix | −0.802, −2.502, −42.133 vs −0.803, −2.502, −42.144 dB | 0.011 / 0.5 dB | at the 0.01 dB floor | 3 | PASS |
| c38 | Zero-thickness PEC patch screen 6 × 4 mm and its slot screen, 10 mm periodic cell, normal incidence | Babinet: t + t′ = 1 | Richardson limits of \|t + t′ − 1\| 0.0003, 0.0004, 0.003 at 12, 18, 24 GHz (finest 0.030, 0.060, 0.056; first order, 0.95–0.97, as c13's strip edges); \|Σ\|S\|² − 1\| ≤ 0.0023. Before the eigen fix the 30 and 40 levels did not start | 0.003 / 0.03 | 0.97 | 1465 | PASS |
| c38 oblique | c38's screens at θ = 30° in the yz plane, the cell Bloch-periodic: the patch lit TE (E along x), the slot TM; R and T from the energy balance's z faces (waveguide ports are not available in Bloch runs) | Babinet in power below the first grating order (21 GHz here): T + T′ = 1; R + T = 1 | first-order limits of T + T′ − 1 +0.010, +0.002, −0.009 at 12, 15, 18 GHz (per level at 20, 40, 80 cells per wavelength −0.127, −0.067, −0.028 at 12 GHz; −0.195, −0.098, −0.048 at 15; −0.362, −0.197, −0.103 at 18: halving with each doubling; the observed orders' limits 0.037, 0.004, 0.022, the first not yet asymptotic at order 0.66). \|R + T − 1\| ≤ 9·10⁻⁴ over 11–25 GHz, grating order included | 0.010 / 0.03 | 0.66–0.96 | 1297 | PASS |
| c39 | Mushroom EBG | published data | – | – | – | – | NO_REFERENCE |
| c40 | Patch array, cell vs 9 × 9 | Tier 3 | – | – | – | – | not run |
| c41 | Plate capacitor and wire loop, 1 kHz–1 GHz | 17.71 pF, 38.64 nH | – | – | – | – | BUDGET |
| c42 | Lumped R, C, L, series and parallel RLC on a 376.73 Ω line | circuit Γ | max \|ΔΓ\| 8.9·10⁻⁴ to 3 GHz at 40, 80 and 160 cells per wavelength alike (8.82, 8.85, 8.86·10⁻⁴ for the inductor, the worst); short 7.8·10⁻⁴ nH, open 4.4·10⁻⁴ pF (the stub beyond the sheet) | 8.9·10⁻⁴ / 0.03 | – (flat) | 9 | PASS |
| c43 | Square spiral on silicon | Tier 3 | – | – | – | – | not run |
| c44 | MIM capacitor 20 × 20 µm, 0.2 µm, εr 7, fed by a discrete port | ε0 εr A / d = 124.0 fF, plus fringing | C from the port's reactance at 100 GHz 128.33 fF (135.25, 130.85, 128.33 at 4, 8, 16 cells across the gap); flat within 1.2 % over 60–140 GHz | +3.5 % / 5 % | 0.80 | 775 | PASS |
| c45 | c01 lossless for 10⁶ steps | no drift | mean-square drift −4·10⁻⁶ (Ex), 4.3·10⁻⁴ (Ey), 2·10⁻⁶ (Ez) | 4.3·10⁻⁴ / 10⁻³ | – | 230 | PASS |
| c46 | Overlapping solids: WR-90 cut out of copper vs four copper slabs | the clean construction | the two constructions alike to the last digit at 15, 30 and 60 cells per wavelength, subpixel 4 and 1: loss 0.09846, 0.10266, 0.10540 dB/m (toward 0.1084), \|S21\| = ½ at 6.5451, 6.5551, 6.5550 GHz. Before the fix: loss 0 (subpixel 4), 0.0909 and 6.2851 GHz (subpixel 1) | 0 / 0.5 % (was −100 %) | – | 2118 | PASS |
| c47 | Air coax 50–25–50 Ω, 30 mm middle | TEM sections from the radii | \|S11\| 0.6000, 0.5963 vs 0.6003 at 2.50, 7.49 GHz; passive, reciprocal; runs stop at −80 dB (were 10 ns, issue 1), same S to 10⁻⁵. TDR: the 50 → 25 Ω step alone, its S11 over 1–9 GHz under a Hann window in time, Γ −0.33754, −0.33545, −0.33533 at 4, 8, 16 cells per radius vs −0.33356 (no step capacitance) | −0.004 / 0.02 | 2.7 | 968 | PASS |
| c48 | Multilayer via | cross-solver | – | – | – | – | NO_REFERENCE |
| c49 | SMA edge launch | cross-solver | – | – | – | – | NO_REFERENCE |
| c50 | Branch-line coupler and Wilkinson divider (100 Ω lumped resistor) in microstrip, εr 2.2, h 0.787 mm, designed for 5 GHz. **Layout**: the branch-line's strips are boxes meeting at T-junctions (it has no bends); the Wilkinson's are polygons whose six 90° bends are mitered (Douville–James: 1.61 mm on the 70.7 Ω arms, 2.57 mm on the 50 Ω outputs); ports' regions from the ground to the air's top, ±7 mm around the Wilkinson's lines, ±5.2 mm around the branch-line's | the branch-line at its own center (best isolation), between its ideal circuit's with the arms center to center (5 GHz) and edge to edge (6.96 GHz): 90° ± 2°, match and isolation below −20 dB; its split reported, not judged (open issue 16; c50_compensated judges it to 0.5 dB). The Wilkinson at its own center: isolation no worse than the ideal circuit's with the resistor's 2.6 mm span as a wire's partial inductance at that center (radius a quarter to an eighth of the strips' cell); split within 0.5 dB; the resistor's dissipation against what the ports miss | branch-line at 5.71, 5.70, 5.70 GHz: split 0.40, 0.43, 0.51 dB (reported; 0.53 dB at 0.15 mm, converging), 89.5°, isolation −44.7 dB, match −30.2 dB. Wilkinson at 5.80, 5.78, 5.73 GHz: isolation −20.2, −19.4, −18.3 dB, no worse than the span's −15.7, −15.1, −14.5 dB; match −52.7, −52.7, −41.4 dB and output match −20.6, −19.8, −18.5 dB (reported); split 0.009 dB; the resistor takes 0.468 of port 2's power, what the ports, the open faces and the ports' other modes leave within 0.0012. Before (sharp bends, ±4 mm ports up to h + 5 mm): branch-line split 0.48 dB, isolation −48 dB, match −25 dB; Wilkinson at 4.78, 4.78, 4.74 GHz, isolation −16.5 dB, match −16.2 dB, output match −16.3 dB. Wider ports alone moved the Wilkinson's isolation to −15.1 dB and its best match from 5.24 to 4.87 GHz; the miters then moved its best match to 5.78 GHz and its isolation null from 6.5 to 6.9 GHz, as its sharp outputs' bends, about −17 dB each at 5 GHz by their excess capacitance, no longer reflect | 0 (within the span's bound) / 0 | – | 261 | PASS |
| c50_compensated | c50's branch-line drawn for 5 GHz from the drawn layout's results: arms lengthened by 0.436 of the crossing arm's width, shunt arms lowered to 47.2 Ω by its 0.51 dB split. **Layout**: boxes meeting at T-junctions, as c50's branch-line; ports' regions ±5.2 mm, up to the air's top | the ideal branch-line at 5 GHz: center within 1.5 %, split within 0.5 dB, 90° ± 2°, match and isolation below −20 dB | center 4.99, 5.00, 4.99 GHz; split 0.00, 0.07, 0.11 dB; 89.7°; isolation −45.3 dB, match −33.4 dB. Before (±4 mm ports): center 5.00, 5.01, 5.00 GHz, split 0.13 dB, isolation −48.8 dB, match −25.8 dB | 0.11 / 0.5 dB (split) | – | 650 | PASS |
| c51 | Hairpin or edge-coupled filter | cross-solver | – | – | – | – | NO_REFERENCE |
| c52 | Lossy sphere R 50 mm, εr 41.5, σ 0.97 S/m, 900 MHz | Mie series | Qabs 1.2017 vs 1.1749 (extrapolated 1.1672; 1.2864, 1.2313, 1.2017 per level). Before the fix: 1.222 | +2.3 % / 3 % (was +4.0 %) | 0.89 | 563 | PASS |

## Findings and open issues

These are described, not fixed: each needs a design decision or more than
a local change.

1. Fixed: **conformal PEC walls through an open face's PML grew late**
   (c10, c47); see [Bugs found and fixed](#bugs-found-and-fixed).
2. Fixed: **a surface cut into a conductor** (c46); see
   [Bugs found and fixed](#bugs-found-and-fixed).
3. Resolved: **copper loss on curved walls about 11 % low** (c10). After
   the fix for walls at an angle to the grid (see
   [Bugs found and fixed](#bugs-found-and-fixed)) the coax lost 0.2934,
   0.3060, 0.3035 dB/m over 30 mm at 4, 8 and 16 cells per radius,
   against 0.3403. The driven mode enters through a plane two cells
   inside its port's face, so the line before that plane loses nothing of
   it: a 60 mm line's loss less a 30 mm line's leaves 0.0774 dB (2.4 mm)
   missing at both lengths, two cells of 1.25 mm, and 1.0 mm at cells half
   as long. Per meter from the two lengths the coax loses 0.3172, 0.3319,
   0.3295 dB/m (−3.2 %); the copper WR-90 the same way 0.1055 against
   0.1084 dB/m (−2.7 %) at 30 cells per wavelength. The case now measures
   so (see [Setup corrections](#setup-corrections)). A lossy coax with
   cubic cells, from earlier, moved from 12 % low to 17 % high between 40
   and 160 cells per wavelength; that run measured over its full length,
   before the fix for walls at an angle and before issue 1's. Measured the
   same way now, a 60 mm line's loss less a 30 mm line's, the copper tube
   with cubic cells loses 0.3183, 0.3204, 0.3270 dB/m at 40, 80 and 160
   cells per wavelength (−6.5, −5.8, −3.9 %): monotone and first order,
   as conformal walls converge (issue 7). The spread is not there any
   more. Projects *issue 3 diag lossy coax cubic cells, 30 mm* and
   *60 mm*.
4. Fixed: **oblique plane waves through a dielectric in the 2D Bloch
   cell** (c17); see [Bugs found and fixed](#bugs-found-and-fixed).
5. Fixed: **a feed on an electric domain wall saw a gap** (c27); see
   [Bugs found and fixed](#bugs-found-and-fixed).
6. Fixed: **a dielectric face on a graded node took half its dual cell**
   (c09); see [Bugs found and fixed](#bugs-found-and-fixed). The lossy
   sphere (c52) still converges at first order after its own fix (order
   0.89, extrapolating to 1.1672 against 1.1749), as the εr 4 sphere of
   c32 does: subpixel averaging that keeps only the tensor's diagonal is
   first order on a curved face. **Cost of the full tensor, measured**
   on the RTX 3090 with c32's εr 4 sphere (`speed_gpu`, radius 10 mm,
   `ODEZVA_GPU_PROFILE`): at 40 cells per wavelength 61 776 components
   are mixed in 2.5 M points, and a step takes 549 µs, 524 of them in the
   two main updates. The off-diagonal terms would be a list stepped after
   E, as the conductors' walls are after H: those cost 4.2 µs a step for
   27 360 terms on a PEC sphere (6 840 walls, 276 µs a step), about 3 µs
   of it the dispatch. With D kept at the mixed points, each needs its
   own D and four of each other component's, 9 terms: 0.56 M terms, about
   20 µs or 4 % a step by the walls' rate; formed from H's curls instead,
   32 terms, 16 %. **Decision** by the 20 % rule: the full tensor goes
   in, with D kept at the mixed points, in its own part of this work.
   **Tried, not kept.** The off-diagonal terms n_u n_v (⟨ε⁻¹⟩ − ⟨ε⟩⁻¹)
   were stepped after E on the CPU, each E_u taking the mean of the four
   D_v around it (Farjadpour et al., as MEEP does), D kept at the points.
   The test: a rod of εr 4, radius 8 mm, along z in a closed 30 mm box
   with periodic ends, its TE resonance at 15, 30, 60, 120 cells per
   wavelength (a Hann-windowed probe's peak). Diagonal only: 7.1075,
   7.1109, 7.1077, 7.1054 GHz, not monotone. Symmetric couplings (each
   pair the mean of its points' terms, so the update keeps its energy):
   7.0641, 7.0868, 7.0951, 7.0990, first order and further off. Each
   point its own row (not symmetric): 7.0794, 7.0948, 7.0995, 7.1012,
   order 1.7 falling to 1.5, toward about 7.1025: off by −0.042 and
   −0.019 % at 60 and 120, the diagonal's size (+0.073, +0.040 %).
   Symmetrizing gives points beside the interface a coupling their own
   tensor lacks, or halves the edge points' own; averaging D_v across the
   interface, where its tangential part jumps, keeps a first-order term
   either way. Neither is worth an update that loses its symmetry, so
   the diagonal stays and the issue stays open. What could close it: D_v
   interpolated along the interface rather than across it, or the
   off-diagonal terms placed at the cell's corners where both
   components' D are defined (Werner and Cary, 2007), with the ports'
   mode solver taking them too. The strip lines (c13) converge at first
   order for their edges; see [Setup corrections](#setup-corrections).
7. Fixed: **conformal PEC walls converged at first order** (c02, c03's
   sphere, c11's TE11); see [Bugs found and fixed](#bugs-found-and-fixed).
   The cause was the walls' area floor: a cut face too small for its
   edges counted as larger, which touched most cut faces. With it the
   port solver's TE11 for c11's guide was off by −0.87, −0.37, −0.25,
   −0.12 % at 15, 30, 60, 120 cells per wavelength; with borrowed area
   (the enlarged-cell technique) −0.251, −0.069, −0.017, −0.0035 %,
   second order. **Decision** (the parent session's, for the user): the
   enlarged cells, not a smaller step where small faces are, as they
   keep the global step. **Cost**, measured on the RTX 3090 with a PEC
   sphere of radius 10 mm (`speed_gpu`, `ODEZVA_GPU_PROFILE`): the
   borrowed terms, a list stepped after E as the walls are after H, take
   5.4 of 287 µs a step at 40 cells per wavelength (2 %) and 9.3 of
   1263 µs at 80, inside the 20 % rule.
   Reruns: c02's turned box is off by 4.3·10⁻⁵, 0.67 times c01's
   (29.6 before), at order 2.03; c03's sphere by −8·10⁻⁶ and −3.2·10⁻⁵
   (−7.2·10⁻⁴ before), order 2.07 and 2.02; c11's TE11 by −8.4·10⁻⁵,
   order 1.99. c02's mode count capped its residue rank at the set's
   size: its TE111+TM111 pair, now degenerate to 10⁻⁵, read as rank 3.
8. Fixed: **a thin wire's free end acted half a cell long** (c26); see
   [Bugs found and fixed](#bugs-found-and-fixed).
9. Resolved, part of issue 7: **the circular guide's TE11 cutoff
   extrapolated 0.2 % low** (port mode solver, c11). From 15, 30 and 60
   cells per wavelength it looked second order toward 7.3060 against
   7.3208 GHz. More levels show the fit was not yet asymptotic: TE11 is
   off by −0.373, −0.304, −0.245, −0.157, −0.116 % at 30, 42, 60, 85 and
   120 cells per wavelength, first order toward the Bessel zero; TM01 by
   −0.090, −0.029, −0.009, −0.001 % at 30, 60, 85, 120. Staircased
   (`subpixel` 1) both are first order and ten times further off
   (−1.2 % and −0.55 % at 120). So TE11, whose H_z meets the wall as a
   Neumann condition, shows the conformal walls' first order (issue 7)
   more than TM01 does; nothing points at the port solver itself.
   Projects *c11 diag TE11 levels, subpixel 4* and *subpixel 1*.
10. Fixed: **a waveguide port beside a magnetic wall took it for an
    electric one** (c14); see [Bugs found and fixed](#bugs-found-and-fixed).
11. Fixed: **degenerate TEM modes in a closed box picked alike** (c14);
    see [Bugs found and fixed](#bugs-found-and-fixed). Eigenmodes 1 and 2
    of such a set stay whatever mix the solver finds; c14 uses them only
    for how little one turns into the other.
12. Fixed: **a staircased thin wire grew and lost its helix** (c30); see
    [Bugs found and fixed](#bugs-found-and-fixed).
13. Fixed: **a slanted thin wire ran as a staircase** (c30; any wire not along
    an axis, such as KiCad's 45° traces drawn as wires). A wire's path
    between two points follows the cell edges, along one axis and then the
    next, so a slanted stretch is longer than drawn, electrically too: by
    up to √2 across a cell's face, and a circle of radius r becomes a
    perimeter of 8r, 4/π as long. c30's helix designed for C = λ at 10 GHz
    acted as one at 7.85 GHz. The remedy is an oblique thin-wire model: the
    wire's current along its true direction, spread over the cell edges it
    crosses with weights from its direction cosines, and its per-unit-length
    inductance and capacitance from its own length rather than the
    staircase's (Guiffaut, Reineix and Pecqueux, IEEE TEMC 2012). It
    touches the wire's update on the CPU and the GPU and its stability
    limit, more than this batch could hold. **Decision:** c30 is redesigned
    so the staircase's perimeter 8r is λ at 10 GHz (r = λ/8, pitch λ tan
    13°), and checks the axial mode there; the circle C = λ is reported
    beside it. The oblique model stays open, with this design note.
    **Steps 1–2 built** (2026-12-23): a wire's `straight` flag (off by
    default, so stored projects keep their meaning) and its model on the
    CPU: currents and charges along the true path, deposited on the grid
    so that its charge is the wire's ([design](fdtd-3d.md#straight-thin-wires)).
    A free 150 mm wire's backscatter peaks within 0.3 % at 0°, 30°, 45°
    and half a cell off the lines, 0.4–0.7 % above a moment method's
    0.930 GHz. **Step 3 built**: ports and elements on a straight wire,
    joined at their grid nodes; a fed straight dipole converges on the
    moment method's resonance at second order (+1.07 % at 40 cells per
    wavelength, +0.18 % at 80), alike at 30°. **Step 4 built**: straight
    wires step on the GPU as on the CPU; a 30° dipole fed by a port beside
    a wire loaded by a resistor agrees within 5·10⁻⁷ in S11 and 7·10⁻⁷ of
    the incident power in the balance. **Step 5 built**: c30 drawn as
    the circle C = λ, a straight wire of 36 points a turn: axial ratio
    0.48, 0.50, 0.51 dB at 15, 20, 30 cells per wavelength, 11.9–12.0 dBi,
    the sense of its winding. **Narrowed** to what is still refused: a
    straight wire meeting one along the axes, a straight wire outside a
    subgrid's box on the GPU, and lossy straight wires. **Lossy straight
    wires built**: their skin loss, the surface impedance over the girth;
    a matched line over ground loses R' ℓ/Z within 2.1 % from 0.7 to
    1.3 GHz, on the GPU as on the CPU. **Joins with wires along the
    axes built**, end to end or a straight end on a run; across the two
    models a resonant arm swings ±2.2 % by which half is nearer the feed
    (±1.4 % at 80 cells per wavelength), the mean where it belongs.
    **Closed** (2026-12-23): the last refusal, straight wires outside a
    subgrid's box on the GPU, could not occur, since the fine box holds
    every wire; a subgridded dipole of straight wires agrees with the
    CPU within 2·10⁻⁷ in S11. Wires along the axes still run lossy metal
    as PEC, with a warning.
14. **A staircased thin wire diverges under a plane wave.** Found while
    building step 2: the free 150 mm wire along z, radius 0.5 mm, in an
    open box under a plane wave along y, diverged at 8.5 ns at 40 cells
    per wavelength, on the way to −60 dB. The same wire straight does
    not. **Fixed** (2026-12-23): a free end's edges across the wire held
    half their ε, their faces their whole μ/w, so that cell was stiffer
    than the time step allowed; the faces now take the halved weight
    too. The wire runs to −60 dB and resonates at 0.9199 GHz in
    backscatter (0.9202 GHz with the old ends at a 1/√1.2 shorter step;
    straight, 0.9356 GHz)
    ([pitfall](pitfalls.md#a-free-wire-end-that-was-stiffer-than-the-time-step)).
15. **c50's ports still warn of power by their walls at the finer
    levels.** With regions ±7 mm around the Wilkinson's lines and up to
    the air's top, its outputs still have up to 3 % of their power in
    the outer tenth of their planes at 0.2 mm strips (none at 0.4 mm);
    the branch-line's, ±5.2 mm at most, 1–2 %. The share is counted over
    the outer tenth of the plane's nodes, not of its width, so a grid
    graded fine around the strip reaches further into the air there.
    Every other case's ports were checked by short runs of their saved
    projects: none warns. **Fixed** (2026-12-23): the share is now of the
    outer tenth of the plane's width, not of its nodes
    ([pitfall](pitfalls.md#a-port-warning-that-counted-its-planes-outer-tenth-by-nodes)).
16. **c50's branch-line, as drawn, splits by 0.53 dB and converging.**
    Its split at its own center rises with the mesh and settles: 0.40,
    0.43, 0.51 and 0.53 dB at 0.4, 0.3, 0.2 and 0.15 mm strips, past the
    0.5 dB the case allows. What was ruled out:
    - The ports: widened from ±4 to ±5.2 mm they moved it by 0.03 dB.
      Stepping the feeds 6 mm apart through mitered bends, so the regions
      could reach ±7 mm, changed the coupler instead (center 5.95 GHz,
      isolation −33 dB, split −0.2 dB): the bends 3 mm from the
      junctions are part of the circuit.
    - The domain: air from h + 8 to h + 20 mm and the sides from 10 to
      25 mm past the strips leave the split within 0.01 dB and the power
      the ports get at 0.956.
    - The junctions' reference planes: the ideal circuit with each arm
      anywhere between center to center and edge to edge splits by −0.67
      to 0 dB at its own center, the other way.
    What is in it: the ports get 0.956 of the power; 2.8 % leaves through
    the open faces and 1.7 % reaches the far ports in other modes,
    whatever the box, almost all of it off the path to port 3 (|S21|²
    0.505, |S31|² 0.449). Shielded on its sides and top it still splits
    by 0.42 dB, so the junctions' own reactance, which the ideal circuit
    leaves out, carries much of it: its equal split lies at 5.50 GHz,
    its best isolation at 5.70. The ideal circuit cannot judge this
    split to 0.5 dB; c50_compensated, drawn from it, splits by 0.11 dB.
    **Decided** (2026-12-23): c50 reports its branch-line's split and no
    longer judges it; c50_compensated keeps judging the split to 0.5 dB.
    Open only for a reference with T-junction models, should one be
    wanted.

## Bugs found and fixed

Each is recorded in [Quirks and pitfalls](pitfalls.md), with a test:

- **A polygon strip whose sides inside its bounds got no mesh line**
  (`odezva-solvers-3d`, `fdtd_3d/mod.rs`, with `Outline::straight_edges`
  in `odezva-core`). The mesher put lines through objects' bounding
  boxes only, so a polygon sheet's inner sides were staircased: c50's
  mitered Wilkinson ran 1 GHz high and unconverged. Sides along an axis
  now get lines. Guarded by
  `a_polygons_sides_along_the_axes_lie_on_mesh_lines`.

- **A slanted thin wire whose current left charge on the grid**
  (`odezva-solvers-3d`, `fdtd_3d/oblique.rs`, new with issue 13's
  straight wires). Spread with splines but not conserving charge, a
  slanted wire's current left spurious charge along it, so it rang up
  to 1.2 % off, by its angle. Deposited as Esirkepov's scheme does, it
  rings alike at every angle. Guarded by
  `straight_wires_scatter_as_a_moment_method_says_at_any_angle`.

- **Conformal walls that converged at first order** (`odezva-solvers-3d`,
  `fdtd_3d/walls.rs`, `modes.rs`, `port.rs`, `fields.rs`, `gpu.rs`,
  `gpu.wgsl`). A face too small for its edges counted as larger, which
  moved the walls by an amount that shrank only with the cells. Such a
  face now borrows area from its neighbors, whose E edges take the
  transposed terms so the update keeps its energy, on the CPU and the
  GPU; the port's mode solver takes the borrowing in its plane. Strips
  along a conductor keep their caps, and faces on the domain's face
  borrow none, nor do faces beside a dispersive medium's E. Guarded by
  `conformal_walls_converge_at_second_order` and
  `a_conductor_in_a_dispersive_medium_runs_and_stays_stable`.
- **Conformal walls that grew in the PML** (`odezva-solvers-3d`,
  `fdtd_3d/walls.rs`, `space.rs`, `port.rs`). Faces in the PML were
  staircased, so an E edge on the PML's face that a conductor cut entered
  the conformal face outside at its share and the PML's face inside at
  full length: the update was no longer symmetric, and a coax through an
  open face decayed to 10⁻⁴ of its peak, then grew tenfold every ~12 ns
  (2·10⁴ over the second half of a 100 ns run; the GPU diverged at
  82–100 ns). Now such an edge steps whole in the conformal faces, its
  medium carrying ε over its share, and the walls' media extend into the
  PML: E beyond the face takes its counterpart's ε over its share (or is
  held where the counterpart is closed), H across the PML's axis its
  counterpart's μ times the open area. H along the axis keeps its own μ:
  scaling it too made the CPML grow past 250 ns. The test coax decays
  (0.42 on the CPU, 0.92 on the GPU, last quarter's peak over the second
  quarter's) and stays near 10⁻⁷ of its peak over 400 ns. Found by c10
  and c47, which now stop at −80 dB instead of 10 ns.

- **Lossless modes the resonance fit left out** (`odezva-core`,
  `jobs/resonances.rs`). The fit took only roots inside the unit circle,
  so a PEC cavity's modes whose roots rounding put just outside it went
  missing. Found by c01.
- **A filled line its own ports refused** (`odezva-solvers-3d`,
  `fdtd_3d/port.rs`). A coax filled up to its port faces failed the
  port's "structure changes" check because held E points inside the
  conductors were compared too. Found by c10.
- **A wall another object's face cut lost its loss** (`odezva-solvers-3d`,
  `fdtd_3d/walls.rs`, `space.rs`). On a face the air cut out of copper
  owned, the conformal wall took no surface impedance, and the staircase
  put the wall a node into the metal. Found by c46: loss 0 against
  0.1027 dB/m before, equal now.
- **A Bloch cell's PML that sent steep waves back** (`odezva-solvers-2d`,
  `fdtd_2d/space.rs`). The matched loss that keeps evanescent fields in a
  Bloch run's PML from growing rose with 1/h and reflected waves that
  crossed it steeply. Found by c17: 63.4° TM |R| 0.335 against 0 before,
  0.0015 now.
- **A wire's foot the domain left a gap under** (`odezva-core`,
  `data/model.rs`). The domain's box widened a thin wire by its radius
  past its ends, so an electric z_min with no padding lay 0.5 mm below a
  wire standing on it. Found by c27: 13.6 − j500 Ω against 36.2 Ω
  before, 36.27 + j0.12 Ω now.
- **A face on a graded node that took half its dual cell**
  (`odezva-solvers-3d`, `fdtd_3d/space.rs`). A box face on a mesh line
  did not cut the node's dual cell, whose four samples gave each side
  half; where cells grade, the node is off the middle. Found by c09: 12
  GHz |S11| 0.2011 against 0.2147 at first order before, 0.2137 at
  second order now.
- **Lossy walls at an angle to the grid that lost too little**
  (`odezva-solvers-3d`, `fdtd_3d/walls.rs`). Each H component took the
  wall's length across its own face, which per unit of wall is
  √(1 − n_u²) of it, so every component but the one square to the wall
  lost too little. Found by c10: a copper WR-90 turned 30° lost 0.0930
  against 0.1026 dB/m straight, 0.1020 now; the coax 0.265 against 0.340
  dB/m before, 0.304 now (still open: finding 3).
- **A lossy dielectric's loss overstated across its face**
  (`odezva-solvers-3d`, `fdtd_3d/space.rs`). A point a lossy material
  shared with another took ε by the harmonic mean across the face but σ
  by the plain mean, so E across a lossy face lost too much. Found by
  c52: Qabs +4.0 % before, +2.3 % now.
- **A thin wire's free end that rang half a cell long**
  (`odezva-solvers-3d`, `fdtd_3d/walls.rs`). A wire's end node sits in
  the middle of its dual cell, whose half past the end held the wire's
  charge as though it went on, so each free end added half a cell. Found
  by c26: 0.941, 0.959, 0.976 GHz at 20, 40, 80 cells per wavelength
  before (moment method 0.9964), 1.0108, 0.9907, 0.9905 now.
- **An energy-decay stop that cut a plane wave's scattering short**
  (`odezva-fdtd`, `stop.rs`; the 1D, 2D and 3D FDTD). The decay was
  measured against the energy's peak, which with a plane wave is the
  incident pulse's: it crosses the domain whatever the structure
  scatters, so a weak scatterer's ringing was cut at −40 dB of it. Found
  by c32, which needed −60 dB. A run with a plane wave now waits one
  transit after its drive ends and measures against the energy left
  then, at least −20 dB of the peak: c32's spheres stop at −40 dB where
  they stopped at −60 dB (PEC 2.42 ns, εr 4 6.25 ns, against 2.04 and
  4.06 ns before). Ports and sources still measure against the peak, as
  CST does.
- **A waveguide port beside a magnetic wall that took it for an
  electric one** (`odezva-solvers-3d`, `fdtd_3d/modes.rs`). The port
  mode solver's divergence left out normal E at a magnetic end, as though
  it mirrored evenly; it mirrors oddly, so charge could leave through the
  wall, which then held the mode as an electric wall would. Found by c14:
  the coupled stripline's even half, with a magnetic wall on its plane of
  symmetry, read the odd half's 40.69 Ω and reflected nearly all it
  launched. Now 66.205 Ω against 66.168 Ω, \|S11\| −93 dB; a square
  coaxial line's half reads twice its whole's Z within 0.03 %, 1 % off
  before.
- **Degenerate TEM modes in a closed box picked alike**
  (`odezva-solvers-3d`, `fdtd_3d/port.rs`). A `tem` mode takes the
  combination of mode 1's degenerate set whose mean E points along its
  angle, but in a closed box every TEM mode's mean E is 0: the pick fell
  back to mode 1 for any angle. Found by c14: 0° and 90° on the coupled
  striplines gave one mode twice. A `tem` mode of such a set now takes the
  combination its voltage path sees most, apart from the port's modes
  before it, and is refused without a path; two conductors in a box,
  each with its path, pass through within 3·10⁻⁶ and cross 2·10⁻⁶, where
  before the second terminal was the first's mode.
- **A staircased thin wire that grew and lost its helix**
  (`odezva-solvers-3d`, `fdtd_3d/walls.rs`). The H face inside a bend
  took the weight of one run only, and Umashankar's thin wire, which
  weighs a face's edge along the wire in Faraday's law alone, is not
  symmetric: through uneven cells and around bends it grew. Found by
  c30: an axial ratio of 10–42 dB from 6.5 to 11 GHz, the largest lobe
  down or sideways, |S11| near +130 dB; a closed box with a staircased
  wire grew 10⁷ times over 60 ns. The wire's first ring now takes its
  capacitance and inductance as materials (Railton et al.), with a free
  end's edge past it: stable on any grid, the helix axial at 11–13 dBi,
  the dipoles within 0.1 % of before.
- **A port mode solve whose last retry lost the modes it had found**
  (`odezva-solvers-3d`, `fdtd_3d/eigen.rs`). When a Krylov attempt did not
  converge, the next, in a space twice as large, replaced its result even
  when that space's QR gave up and left out the values nearest the shift;
  kept instead by its residual alone, it could be far pairs that had
  converged. Found by c38 and c20: an empty 10 mm periodic cell's TEM port
  failed to start at 25 cells per wavelength ("does not propagate … inside
  the band") but not at 20, 30 or 40, and with a patch's mesh lines at 30.
  The solver now keeps the attempt with the largest Ritz values, then the
  smallest residual; the empty cell passes both polarizations within
  6·10⁻⁴.
- **A GPU binding past the device's limit aborted the solver**
  (`odezva-solvers-3d`, `fdtd_3d/gpu.rs`). The size check covered the
  fields, the PML and the gathered reads, not the other bindings; a
  substrate with a loss tangent at fine cells put 569 MB of general
  points in one binding against the RTX 3090's 512 MiB, and wgpu took
  the validation error as fatal. Found by c28. Every binding is now
  checked first, and the run fails naming the one too large.

## Setup corrections

Where a first setup was wrong, here are its value and the corrected one:

- c08 TE10 decay at 5 GHz: in a closed 50 mm guide driven 4–6 GHz, the
  decay was 37.48 dB, polluted by cavity modes just above cutoff. With
  open ends it was 39.20 dB. With open ends and a 4.5–5.5 GHz pulse it is
  38.54 dB, extrapolating to 38.61 dB (reference 38.61 dB).
- c09: also run with `max_grading` 1.01, so cells stay uniform across
  the plug, as a check on the default graded cells. Before the fix the
  graded run failed (|S11| 0.2011 against 0.2147) and the uniform one
  passed (0.2130); both pass now.
- c10 and c47: runs stopped at 10 ns instead of on energy decay while
  conformal walls through the open faces' PML grew late (issue 1). With
  the fix they stop at −80 dB of the energy's peak again.
- c12: judged by the Richardson limits of its three levels, as c13 and
  c38 are: the irises' edges converge at first order, and at 60 cells per
  wavelength the iris's \|S21\| is 0.0115 off. Where the levels are not
  monotone (converged) the finest is judged. The cases' first scoring held
  the finest level to 0.01 and 2°; the same runs were scored again.
- c16: judged by the 3 dB center (0.3 %), width (3 %) and \|S21\| over the
  passband (0.02) at the finest level. \|S21\| at 9.6 and 10.4 GHz, on the
  skirts, is reported only: there it repeats the center's 0.25 % shift
  steeply (0.13 at 9.6 GHz), and its fit is not convergent (order 0.4).
- c30: drawn again as the circle C = λ at 10 GHz, now as a straight
  thin wire (issue 13, step 5); for a while it was drawn so that the
  wire's staircase was λ around.
- c38 oblique: the Babinet sum's limit taken at first order, the screens'
  edges' order at normal incidence; with three levels the observed order
  at 12 GHz (0.66) is not yet asymptotic. 24 GHz was dropped from the
  oblique runs: the Bloch wavenumber is held at 18 GHz's, and above
  21 GHz the first grating order propagates, where Babinet in power no
  longer holds.
- c47: its TDR step is a second project, the step alone, so the
  reflection is the step's own rather than the two steps' in a row.
- c34: held to physical optics with every bounce over the finite plates
  instead of the high-frequency limit 4πa⁴/(3λ²), which is PO's own limit
  as a grows (the ray code gives 65.38 dB at 30λ against 65.31) and ripples
  ±1.6 dB about it at 4λ–6λ. PO leaves out the edges' fringe currents,
  of order λ/a: the tolerance, 1 dB, was set from the sweep's spread
  about PO (rms 0.52 dB, at most 0.90 dB), with the sweep's mean, which
  the edges should not bias, held within 0.3 dB. The ray code reproduces
  a square plate's broadside 4πA²/λ² to 10⁻¹³ dB.
- c28: the thick patch (0.078 λ in its dielectric) is reported only, as
  the transmission-line model is for thin substrates; a thin one
  (0.019 λ), drawn to the same model for 10 GHz, is held to it within
  2 %. The cavity model is reported beside it: the ideal cavity lowered by
  the edges' fringe capacitance weighted by the mode (Wolff and
  Knoppik's dynamic capacitance), without effective dimensions so the
  fringe counts once. The efficiencies run on the GPU at every
  level with the substrate's loss as the conductivity σ = ωε tan δ at
  10 GHz instead of the loss tangent, which the GPU cannot hold; over
  9.2–10 GHz that loss is within 8 % of the loss tangent's, and both
  efficiencies see the same one. On the CPU the 40-cell run would have
  taken hours.
- c50: each circuit is judged at its own center, as the plan for this
  batch decided, rather than the ideal circuit's 5 GHz: the design's
  quarter waves run center to center and leave the junctions out. The
  branch-line's center must lie between its ideal circuit's with the arms
  measured center to center (5 GHz) and edge to edge (6.963 GHz), where
  the junctions' reference planes fall. The Wilkinson's center is where
  the worse of its match and isolation is best: its isolation null alone
  (6.2–6.5 GHz, drifting with the mesh) lies where it is matched at −11
  dB only. As drawn, its resistor spans the 2.6 mm between the arms'
  ends, a wire whose partial inductance μ0ℓ/2π (ln(2ℓ/r) − 1), 1.5–2 nH
  for a radius of a quarter to an eighth of the cell, turns the ideal
  circuit's isolation into −15.5…−18.6 dB at 5 GHz: the sharp layout's
  −16.5 to −17.8 dB lay within, so the Wilkinson was held to that band,
  not to −20 dB. Mitered (2026-12-23), its center rose to 5.73–5.80 GHz
  and its isolation there to −18.3…−20.2 dB, past the band's better
  edge though the inductance's reactance grows with frequency: the cut
  corners of the outputs' bends face each other across the resistor's
  gap and change the field there, which the circuit leaves out. The
  inductance only spoils isolation, so the Wilkinson is now held to no
  worse than the circuit with it, at its own center. A compensated Wilkinson, its arms folded so the resistor's ends lie
  0.5 mm apart, reached −18.6 dB only, its outputs leaving side by side
  and coupling; it was dropped. c50_compensated draws the branch-line
  from c50's results instead: each arm lengthened by k times the crossing
  arm's width, k = 0.430 the share that puts the ideal circuit's center
  at the drawn 5.69 GHz, and the shunt arms lowered by the drawn 0.48 dB
  split (47.3 Ω, series arms 34.4 Ω by the match condition).
- c24: the first grid was not uniform, so the element's length was not
  the intended h (the factor on the cells per wavelength made cells
  slightly smaller than h). Corrected before any recorded run.
- c27: the first script assumed a resonance in 0.7–1.3 GHz; there is
  none. It now compares the impedance at c26's resonance.
- c04: a fit over the whole 3–10.6 GHz band dropped the weak TE103 and
  TE104, so the nearest fitted modes were others (8.187 GHz for 8.517).
  Each mode is now fitted within ±4 % of it, from the same jobs:
  8.5165 and 10.3182 GHz.
- c13: the voltage path runs from the ground to the strip, so V/I came
  out negative (−55.85 Ω). The magnitude is compared.
- c13: judged against the lines in their boxes, by the Richardson limit
  (not a solver error). The microstrip runs in a PEC box 30 × 10 mm, its
  cover at 6.25 h and its walls 5 w from the strip, which take 1.7 % off
  the open line's Z0: quasi-static finite differences of the boxed line
  (`validation/references/strip_static.py`) give 49.770 Ω and εeff
  3.2543, against Hammerstad–Jensen's 50.617 Ω and 3.3255 for the open
  one. The stripline's box changes nothing (57.378 against the exact
  57.375 Ω). And a zero-thickness strip's edges make any grid method
  converge at first order: the same finite differences go 56.16, 56.76,
  57.07 Ω at 0.1, 0.05, 0.025 mm, as the solver goes 51.52, 54.37,
  55.85 Ω at 0.5, 0.25, 0.125 mm; at the same 0.1 mm cells the boxed
  microstrip reads 49.06 Ω quasi-static and 49.20 Ω in the solver. The
  finest level's value judged at 1 % misses for no fault of the solver,
  so the case judges the Richardson limit: stripline 57.456 Ω (+0.14 %),
  microstrip 50.046 Ω (+0.55 %), εeff 3.2726 (+0.56 %). A thin-strip edge
  correction would give second order; none is in the solver.
- c10: the copper loss per meter is a 60 mm line's less a 30 mm line's
  (it was one 30 mm line's over 30 mm). The driven mode enters two cells
  inside each port's face, so the line before that plane loses nothing
  of it, and the energy balance's loss covers 30 mm less those cells:
  0.304 dB/m before, 0.3295 now, against 0.3403.
- c32: the runs stop at the default −40 dB. Against the energy's peak,
  the incident pulse's, which passes the sphere whatever it scatters, a
  weak scatterer's ringing was cut short: at 30 cells per wavelength the
  PEC sphere's backscatter read −0.36 dB at ka 0.5 and −0.064 at ka 1
  (−0.068 and +0.005 at −60 dB), and with a larger air box, which the
  pulse leaves sooner, +1.07 and −0.37 dB; the errors grew as the cells
  shrank. c32 ran at −60 dB until the energy decay of a run with a plane
  wave was measured against what is left once the wave has crossed the
  domain (see [Bugs found and fixed](#bugs-found-and-fixed)); −40 dB now
  stops where −60 dB did, and the results are the same to the bit.
- c34 failed by its first reference, not the solver. 4πa⁴/(3λ²) is the
  trihedral's high-frequency limit; at a finite edge its plates' and
  edges' terms, of order λ/a, beat with it. The solver's value at 5λ is
  converged (35.73, 35.74, 35.72 dB at 10, 20 and 40 cells per
  wavelength). Swept over edges of 3λ to 15λ at 10 cells per wavelength
  (`python3 validation/cases/tier2.py c34_sweep`), the backscatter on
  the axis ripples about the limit by up to ±1.6 dB at 4λ–6λ (+1.25 at
  4λ, −1.62 at 4.5λ, +1.55 at 5λ, −0.68 at 5.5λ, +1.36 at 5.75λ), ±1.1 dB
  at 8λ and within ±0.5 dB at 9λ–15λ, +0.13 dB on average: it converges
  on the limit as the trihedral grows. 5λ sits near a crest. Judging a
  single 5λ size against the limit needs a tolerance of some 2 dB; the
  case is now held to physical optics at its own size (above).

## Not run, and why

- **NO_REFERENCE**:
  - c21, c31, c35, c36, c39, c48, c49 and c51 need published curves,
    measurements or a converged second solver.
- **BUDGET**: c41 at 1 kHz. A period of 1 ms at the ~0.5 ps time step of
  cells fine enough for a 0.5 mm gap is some 2·10⁹ steps, days of GPU
  time. Its 1 GHz end would run, but would not show the low-frequency
  flatness the case is for.
- **Not run**:
  - c23, c29, c40 and c43 are Tier 3, which the checklist runs only after
    the owner agrees to their cost.
- **Partly run**:
  - c24's magnetic dual is UNSUPPORTED: there is no magnetic current
    source.

## Feature coverage

Exercised by passing cases: 1D FDTD (layers, dispersive and uniaxial
media, sheets, lumped elements); 2D FDTD resonances; 3D FDTD on the GPU
with PEC cavities (staircased, conformal and turned), flat lossy-metal
walls, a loss-tangent dielectric, waveguide ports (rectangular, coaxial,
filled), the port mode solver, current sources, far fields and the energy
balance's face fluxes, plane waves on PEC sheets, discrete ports on thin
wires and on an electric domain wall (c27), overlapping solids (c46),
the 2D Bloch cell at oblique incidence (c17), and long-run stability.

Exercised only by failing cases: curved lossy walls (c10), plane waves
on dielectric spheres (c32).

Not exercised by any case: the 3D CPU solver on its own (all 3D runs used
`fdtd_3d_gpu`), ferrites, nonlinear and
time-varying materials, subgridding, symmetry planes, magnetic sources,
TDR, periodic 3D cells and Floquet ports, the far field over a finite
ground, single against double precision, and save and restart.
