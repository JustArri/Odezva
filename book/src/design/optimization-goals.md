# Optimization goals and algorithms

Status: proposed on 2026-12-21; nothing here is built yet, and the order
below is a recommendation for the user to decide.

A goal today measures one network entry, a far-field value, the strongest
resonance or a told value. It compares that measure with a target
(`below`, `above`, `equal`) or pushes it (`minimize`, `maximize`), and
adds its weighted squared RMS miss over a band to a sum
([usage](../project/sweeps-optimizations.md#optimizations)). Real designs
ask for more than that, and CST's goals (`<`, `>`, `=`, *move min/max*,
a slope, four norms, sum or max over the goals) cover only part of it.
This page collects what designs in several fields ask an optimizer for,
from papers on antennas, filters, waveguides, metasurfaces and inverse
design. It then proposes the goal kinds that would serve those needs.

## What designs ask for

- **Antennas.**
  - Matching over one or more bands. This is the worst in-band |S11|
    (minimax), not an average: an average lets one deep dip pay for a
    bad band edge.
  - Bandwidth itself, to be made as wide as possible.
  - Resonances placed at given frequencies (feature-based optimization).
  - The smallest footprint that still meets the matching (size as the
    objective, matching as a penalty).
  - Gain, realized gain, efficiency, axial ratio for circular
    polarization, front-to-back ratio, sidelobes and beam direction.
  - For UWB, the pulse fidelity factor and group delay.
  - For RFID tags, the power transmission coefficient
    τ = 4·Rc·Ra / |Zc + Za|² against a complex chip impedance, and the
    read range it gives with the realized gain.
- **Filters.**
  - An equiripple passband with a return loss below a level, and the
    rejection in stopbands as a mask that may differ band by band.
  - Usually a minimax (worst-case) norm.
  - A coupling matrix fitted to a synthesized one: the "Filter
    Designer" goal in CST.
  - Flat group delay in the passband, and the ripple of the insertion
    loss.
- **Waveguides and their components.**
  - Insertion loss and crosstalk into unwanted modes, i.e. mode
    conversion between port modes, and the mode rejection ratio.
  - A flat phase difference (phase shifters, hybrids).
  - Power balance between outputs (dividers, couplers).
  - Isolation, and the single-mode bandwidth.
- **Metasurfaces and periodic cells.**
  - A unit cell's reflection or transmission phase covering 360° across
    a family of cells, with an amplitude floor. This is a goal over a
    sweep, not over one run.
  - Absorption over a band at several incidence angles and both
    polarizations. This is a goal over several setups, usually
    worst-case.
  - The amplitudes of Floquet orders.
- **Photonic inverse design.**
  - Mode overlap (the power into a target mode).
  - The worst case over wavelengths rather than the average, which
    papers find more robust for broadband devices.
- **Everywhere.**
  - Robustness to tolerances: a design that keeps its specs when its
    dimensions shift (yield-driven design, worst case over corners).
  - Trade-offs, shown as a Pareto front of, for example, size against
    bandwidth, rather than collapsed into one weighted sum.

## Proposed goal kinds

### 1. How values over a band become a miss (norm)

Each goal gets a `norm`:

- `rms`: today's.
- `max`: the worst miss in the band (minimax).
- `mean`: the mean miss.
- `coverage`: the share of the band that misses.

Filters, multiband matching and broadband devices mostly want `max`. A
pure maximum is not smooth, so CMA-ES copes better than Nelder–Mead; an
Lp norm with a large p is a smooth stand-in. The study also gets a
`combine` setting, `sum` (today) or `max` over the goals, so the worst
goal drives the search.

### 2. Targets that vary over the band (masks)

A target given as a line from one value at the band's start to another
at its end (CST's slope), or as a list of (frequency, value) points.
This covers filter rejection masks and spectral masks, and any spec that
tightens toward a band edge.

### 3. Bandwidth and coverage measures

- **Bandwidth:** the width of the continuous range around a center
  frequency where a condition holds, such as |S11| < −10 dB, as an
  absolute width or a fractional one, to `maximize` or hold `above` a
  target.
- **Coverage:** the share of a band where the condition holds.

Coverage is smooth to first order where the bandwidth is not, and
"cover 860–960 MHz" becomes "coverage = 100 %".

### 4. Response features

The frequency and level of the n deepest dips, or highest peaks, of a
measure within a range, and each dip's −3 dB or −10 dB width. Goals then
place dips at given frequencies and push them below a level. This is
feature-based optimization: far smoother than S over frequency when the
start is far off, because a dip that sits in the wrong place still has a
location to move. It generalizes CST's *move min/max* and today's
"strongest resonance".

### 5. Relations between measures

A measure built from two others:

- difference (in dB: a ratio) or phase difference: isolation, balance,
  quadrature;
- the spread (max − min) over the band: ripple and flatness;
- the derivative over frequency: group delay −dφ/dω, and its flatness.

This covers couplers, hybrids, phase shifters, dividers, filter passband
ripple and group delay, and the dispersion of waveguides.

### 6. More measures from results

- **Network:** mode conversion between the modes of one port; any S
  entry referred to complex loads (power waves, which exist today); and
  τ against a chip, which is today's `accepted` with a load impedance.
- **Far field:** beam direction, beamwidth, sidelobe level, front-to-back
  ratio, null depth at a direction, axial ratio, cross-polarization, and
  radiation and total efficiency.
- **Periodic:** absorption 1 − |S11|² − |S21|², and Floquet order
  amplitudes.
- **Time domain:** fidelity factor against the excitation, peak field
  in a region (breakdown), ringing (energy left after a time).

### 7. Expression measures

A goal whose measure is a formula over named measures and the
project's parameters. Two examples:

- RFID read range: (λ/4π)·√(P·G·Gr·τ / Pth).
- A footprint from parameters: L·W.

This is the general escape hatch, and it also gives "minimize the size
subject to the matching": a size measure next to penalty goals. It goes
together with expressions in targets and bands, which were asked for
separately.

### 8. Goals over several runs

- **Over several setups:** for example normal and 45° incidence, or TE
  and TM, so each point runs every setup and the goal takes the worst
  (or the mean) over them. This also covers worst-case tolerance
  corners, as setups or parameter offsets.
- **Over a sweep:** a metasurface cell family's phase span ≥ 360° with
  an amplitude floor, where each point runs a sweep of one parameter
  and the goal measures across the sweep.

### 9. Trade-offs (Pareto)

A study with two or three objectives. It keeps the points no other
point beats in all of them, and the GUI plots that front, instead of
fixing weights in advance. This needs a multi-objective algorithm, such
as NSGA-II or MO-CMA-ES, beside today's two.

### 10. Robustness

A study that scores each point by its worst goal, or a Monte Carlo
yield, over tolerance offsets of the parameters. It costs many runs per
point, so it is practical with a fixed mesh and cheap setups, or as a
final pass around the best point.

## The RFID tag as an example

A tag for 865–868 and 902–928 MHz against one chip impedance can be
optimized in two ways:

- **One wide band:** one goal on 865–928 MHz with the `max` norm, or
  coverage of the whole band ≥ 100 % (kinds 1 and 3).
- **Two resonances:** two band goals with the `max` norm (today's goals
  with kind 1), or features that place two dips, at 866.5 and 915 MHz,
  below −10 dB (kind 4). Features converge from a poor start where band
  goals do not.

With RMS today, a narrow band that sits on a dip's flank can meet its
goal on average while missing at its edges.

## Recommended order

1. Norms and `combine` (1): small, and they change how every goal
   behaves.
2. Response features (4) and bandwidth/coverage (3): the multiband and
   matching cases.
3. Relations, ripple and group delay (5), and the further measures (6):
   filters, couplers and waveguides.
4. Expression measures (7), together with expressions in targets and
   bands.
5. Masks (2).
6. Goals over several setups and over sweeps (8): angles,
   polarizations, metasurface families.
7. Pareto studies (9), then robustness (10).

## Algorithms

There are two today: Nelder–Mead (local, a point or two at a time) and
CMA-ES (more parameters, a population at a time). Each FDTD run takes
seconds to minutes, so the budget is tens to a few hundred points, and a
job service runs a batch side by side. Literature on expensive EM
optimization and on derivative-free optimization suggests these:

- **Bayesian optimization (BO).** A Gaussian-process model of the cost
  over the parameters picks the next points by expected improvement. In
  benchmarks it beats CMA-ES at small budgets and few parameters, which
  is the common case here. Batches come from q-EI or Thompson sampling,
  so the workers stay busy. TuRBO, which runs BO in trust regions, keeps
  that edge up to tens of parameters. The GP is a Cholesky solve on a
  few hundred points and can be written in-house. ESA has prototyped BO
  for antenna design in TICRA Tools. **Recommended first.**
- **Trust region with finite differences.** This is what CST's Trust
  Region Framework does: a linear or quadratic model from n + 1 points
  (finite differences, run side by side as one batch), a step within a
  radius, and Broyden updates to save runs. It converges fast near a
  good start, so it is a polish after a global search. Model-based
  derivative-free methods such as BOBYQA work the same way without
  differences.
- **Differential evolution and particle swarm.** These are global and
  parallel, but need hundreds to thousands of points. Surrogate-assisted
  variants (SADEA, which prescreens candidates with a GP) bring that
  down. They suit cheap setups, such as 2D or coarse meshes, or a
  fixed mesh.
- **Multi-fidelity (space mapping).** Coarse runs steer and fine runs
  correct. Verified optimization does this already (output space
  mapping); co-kriging or multi-fidelity BO would use both fidelities in
  one model.
- **Multi-start and hybrids.** Several local searches from a space-filling
  set (Latin hypercube or Sobol points), or a global search followed by
  a trust-region polish, as one study.
- **Multi-objective.** NSGA-II, MO-CMA-ES, or ParEGO (BO on random
  weightings) for Pareto studies (goal kind 9).
- **Adjoint gradients.** The FDTD solver itself can give the gradient of
  an S-parameter cost with respect to every material or shape parameter
  from one extra (adjoint) run, whatever the number of parameters. With
  gradients, L-BFGS-B or MMA, and even topology optimization, become
  possible. This is the largest gain, and the largest piece of work: it
  needs the solver to record fields and to differentiate the meshing of
  moving edges. It is for later, and for the 3D GPU solver.

Recommended order: BO with batches, then trust-region polish (also as a
hybrid after BO or CMA-ES), then DE with a surrogate, and multi-objective
with Pareto studies. Adjoint gradients are a project of their own.

## Learned models and AI

Papers on machine learning for EM design fall into six groups. They
differ a lot in what they need and in how well they work today:

- **Neural surrogates.** A network learns parameters → response
  (S-parameters, patterns) from simulated points, and the search runs on
  it. With transfer learning from related structures, papers report up
  to 88 % fewer simulations. Graph networks on the mesh carry knowledge
  across substrates and shapes. In a study this is a stand-in for the
  Gaussian process of BO once there are many points or many parameters.
  Across studies, a project's earlier runs could warm-start the next
  ones.
- **Neural operators.** Fourier neural operators and their kin learn
  the field solver itself: 2D, parameterized photonic devices, with
  reported speed-ups of 100× and more. They generalize poorly beyond
  their training family, are mostly 2D, and still need the solver to
  check their answers. For research, not for a product's solver.
- **Generative inverse design.** VAEs, GANs and lately diffusion models
  are conditioned on a target response and draw structures that should
  have it. This mostly concerns metasurface cells and absorbers, as
  pixel patterns. Diffusion is preferred for its stable training and
  because it gives many different designs for one target, the
  "one-to-many" nature of inverse problems. Every design must be checked
  by the solver, and the best use is as starting points for an
  optimizer. This is where novel structures come from: the
  [roadmap](roadmap.md)'s AI synthesis item.
- **Reinforcement learning.** An agent edits a structure and is rewarded
  by the solver. It is shown on decoupling metasurfaces, pixel antennas
  and curved-surface antennas, often with imitation of a designer's
  steps. It needs many runs, so it pairs with cheap setups or
  surrogates.
- **Language-model agents.** An LLM builds the model, picks goals and
  runs a numeric optimizer (LADS with SADEA, multi-agent amplifier
  design). Odezva's users are largely agents already: its API, MCP and
  ask/tell studies let an agent choose topologies and goals and leave
  the tuning to the built-in search. That costs nothing new.
- **Physics-informed networks (PINNs).** These solve Maxwell's equations
  by training a network. They are slower and less accurate than FDTD
  for forward problems, so not worth it here.

What Odezva would need, in order:

1. **Datasets from its own runs.** Sweeps and studies already produce
   (parameters → results) pairs. An export of them in a standard form
   (for example arrays per point, with the geometry as parameters or a
   rasterized pattern) lets anyone train on them.
2. **A neural surrogate option in BO**, for many points or parameters.
3. **Pixel or free-form geometry** (a grid of on/off cells, or a level
   set) as something a study can vary. Generative models, RL and
   topology optimization all work on it, together with the adjoint
   gradients above.
4. **Generative models trained on the datasets**, proposing starting
   points for studies.

## Next: a grid with a parameterized mask

Asked for on 2026-12-21; proposed in [grid masks](grid-masks.md). A cell is drawn once, copied into a grid (an
array node, as for arrays today), and a **mask** decides which copies
exist. The mask is a parameter, so a sweep or an optimization turns
cells on and off. This is the pixel geometry above, built from the
project's own nodes. It serves:

- pixel antennas and coding metasurfaces;
- frequency-selective surfaces;
- defects in periodic structures (a missing via in an EBG,
  a missing hole in a photonic crystal);
- the datasets for learned models.

To decide in its design:

- **The mask's form.**
  - A parameter holding a bit string or a list of 0/1 per copy;
  - or one parameter per copy;
  - or an expression in the copy's indices `$i`, `$j`, such as a
    symmetric pattern.
  - Symmetry (mirror, 4-fold) cuts the variables a lot. A
    polarization-insensitive cell needs it anyway.
- **Search over on/off values.** Today's searches move real numbers.
  Binary ones need:
  - a genetic algorithm or binary PSO;
  - simulated annealing;
  - BO with a kernel for binary inputs;
  - or a relaxation: a cell's density between 0 and 1 rounded at the
    end, as topology optimization does, which gradients from an adjoint
    would serve.
- **Meshing.** Cells that touch must join cleanly. A fixed mesh over the
  whole grid keeps the mesh noise out when one cell flips.
- **Showing it.** The mask as a grid of toggles in the GUI and in the
  study's points.

## Sources

- Minimax and multiband matching:
  - [Rapid global antenna design (Sci. Rep. 2025)](https://www.nature.com/articles/s41598-025-96253-7)
  - [Versatile unsupervised antenna design (PMC 2024)](https://pmc.ncbi.nlm.nih.gov/articles/PMC11606976)
  - [Many-objective four-band antenna (Sensors 2018)](https://pmc.ncbi.nlm.nih.gov/articles/PMC6211098/)
  - [Two-stage multiband optimization (IJRFMiCAE 2017)](https://onlinelibrary.wiley.com/doi/abs/10.1002/mmce.21064)
- Features and footprint:
  - [Response features for multi-band antennas](https://doaj.org/article/9aba275315f64a6a9c602e4237f5a14e)
  - [Size reduction by feature-based optimization](https://digital-library.theiet.org/content/conferences/10.1049/cp.2017.0309)
  - [Footprint with penalty functions](https://www.mdpi.com/2079-9292/10/15/1751/htm)
- RFID:
  - [Nikitin et al., power reflection for RFID tags (T-MTT 2005)](https://people.ece.uw.edu/nikitin_pavel/papers/TranMTT_2005.pdf)
- Filters:
  - [Bandler, advanced optimization for filter design](https://macsphere.mcmaster.ca/bitstream/11375/29499/1/Bandler_Advanced_Optimization_Techniques_for_Modern_Filter_Design_IMS_May_23_2010.pdf)
  - [Coupling matrix tuning (MathWorks)](https://au.mathworks.com/videos/tuning-and-response-optimization-of-extracted-coupled-resonator-filter-models-1725251982055.html)
- Waveguides:
  - [Planar waveguide mode converter (patent)](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/10359566)
  - [On-chip mode converter](https://arxiv.org/pdf/1712.01658)
- Metasurfaces:
  - [Inverse design of an ultrathin absorber at oblique incidence](https://arxiv.org/pdf/2504.14901)
  - [Wide-angle FSS absorber](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC10007189/)
  - [Phase coverage objective (patent)](https://image-ppubs.uspto.gov/dirsearch-public/print/downloadPdf/12658595)
- Photonics:
  - [Worst case over the band: achromatic metalenses](https://arxiv.org/pdf/1905.09213)
  - [Mode overlap figure of merit](https://arxiv.org/pdf/2610.11453)
- UWB:
  - [Time-domain synthesis of UWB antennas](https://iris.unitn.it/bitstream/11572/91644/2/A%20time-domain%20approach%20to%20the%20synthesis%20of%20UWB%20antenna%20systems.pdf)
- Multi-objective:
  - [NSGA-II for patch antennas](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC12299512/)
- Robustness:
  - [Yield-driven antenna design (Sci. Rep. 2022)](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC9452521/)
- Algorithms:
  - [BO against CMA-ES at low budgets (arXiv 2303.00890)](https://pdf.arxiv.org/pdf/2303.00890)
  - [Black-box methods at small budgets (arXiv 2310.00077)](https://arxiv.org/html/2310.00077)
  - [TuRBO (arXiv 1910.01739)](https://ar5iv.labs.arxiv.org/html/1910.01739)
  - [BO in TICRA Tools (ESA)](https://nebula.esa.int/sites/default/files/neb_tec_study/2623/public/S_1735_Executive_Summary_Report.pdf)
  - [Surrogate-assisted DE for antennas (Glasgow thesis)](https://theses.gla.ac.uk/84608/1/2024LiuPhD.pdf)
  - [Kriging and response features with PSO (Sci. Rep. 2024)](https://nature.com/articles/s41598-024-60749-5.pdf)
  - [FDTD self-adjoint S-parameter sensitivity (McMaster)](https://macsphere.mcmaster.ca/bitstream/11375/21880/1/Li_Yan_2006Jun_Masters.pdf)
  - [FDTD adjoint antenna optimization (Umeå)](https://people.cs.umu.se/martinb/downloads/Papers/HaWaBe14a.pdf)
- Learned models:
  - [AI in EM metamaterials, a review (EPJ AM 2025)](https://epjam.edp-open.org/articles/epjam/full_html/2025/01/epjam250030/epjam250030.html)
  - [Deep learning EM metamaterials (OSTI)](https://www.osti.gov/servlets/purl/1831824)
  - [Transfer learning for dielectric antennas (IIT Madras)](https://www.ee.iitm.ac.in/uday/pub/2024-jmmct-tl.pdf)
  - [Antenna mesh graph surrogate (arXiv 2612.10190)](https://arxiv.org/pdf/2612.10190)
  - [NeurOLight neural operator](https://arxiv.org/pdf/2209.10098)
  - [Data-aware FNO in the time domain](https://arxiv.org/html/2508.17238v2)
  - [Diffusion for diffractive metasurfaces](https://arxiv.org/html/2506.21748v1)
  - [Diffusion-based EM inverse design](https://arxiv.org/html/2511.05357v1)
  - [RL and imitation learning for antennas (Aalborg)](https://vbn.aau.dk/da/publications/automated-antenna-design-via-domain-knowledge-informed-reinforcem)
  - [LLM-based antenna design (LADS)](https://arxiv.org/html/2504.18271v2)
  - [PINNs in EM design, a review](https://arxiv.org/pdf/2505.03354)
