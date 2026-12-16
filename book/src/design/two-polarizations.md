# Two polarizations in 1D

Fields in 1D are transverse: E and H lie in the x–y plane. Until now the
1D FDTD solved one scalar pair (E, H) along its drive's polarization p,
which needs everything in the run to lie along one axis. Two things don't:

- an **elliptically polarized** plane wave, whose E turns in the x–y plane;
- excitations **solved together** at different angles.

A third, [anisotropic materials](anisotropic-materials.md), fixes the two
systems to x and y.

## The solver

A run now holds **two scalar systems**, along p, the first drive's
polarization, and along q = ẑ × p. With isotropic media they are
independent: each has its own E and H, its own general points and its
own lumped elements, and they are stepped in lockstep. A drive at angle β
drives both, with cos(β − α) along p and sin(β − α) along q. A system no
drive reaches stays at zero and is skipped, so a linear run costs what it
did.

Elements still lie along an axis: a resistor across x acts on the
system along x. One at another angle is refused, as before, but now
"along an axis" means along p or along q.

Recording sees the field as a vector, E = E_p p + E_q q, so monitors,
probes and port waves need no change of meaning. A port takes its waves
along its own polarization, as before. A lossy point's loss is the sum of
both systems' losses, since power is quadratic and the systems are
orthogonal.

A run's energy, for the stop criterion, is the sum of both systems'.

## Elliptical plane waves

A plane wave takes an `ellipticity` e from −1 to 1: the minor axis over
the major one, so 0 is linear (the default) and ±1 circular. Its sign is
the handedness, by IEEE: with e > 0, E turns from p towards q = k̂ × p,
right-handed about the direction of travel k̂. `amplitude` is the major
axis and `polarization.angle` its direction.

A broadband pulse has no single phase, so the quarter period of the
minor axis is a delay at a `reference_frequency`. Absent, that is the
middle of the frequencies of interest. The wave is exactly elliptical at
that frequency and less so away from it: a delay of T/4 is a phase of
90° · f/f_ref. With e > 0 the q component is late, and with e < 0 the
p component is.

The 1D FDTD solves an elliptical wave as two drives in one run: the major
axis along p, and the minor one along q, scaled by |e|.

## Compared with others

- **CST** offers linear, circular and elliptical plane waves, the last
  as an axial ratio and a phase difference at a reference frequency, made
  the same way, as two components with a delay. We take one signed
  ellipticity instead of a handedness switch plus an axial ratio, since
  a scripted sweep from left- through linear to right-handed is then one
  number. A phase difference other than 90° is a rotated ellipse, which
  `polarization.angle` already gives.
- **Meep** and **openEMS** have no elliptical source. Users add two
  sources with a phase or a delay. We make it one excitation, so its
  terminal, signals and results stay one.
- **Lumerical** plane waves are linear; circular comes from two sources
  at 90°, as in Meep.
