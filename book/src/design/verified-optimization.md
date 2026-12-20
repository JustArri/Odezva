# Verified optimization

Status: proposed and built on 2026-12-20
([usage](../project/sweeps-optimizations.md#verifying-on-a-fine-mesh)).

An optimization runs many points, so each must be cheap: a coarse mesh.
But a coarse mesh is wrong by a little, and by a different little at
each point, and the algorithm does not know which part of a point's cost
is the antenna and which is the mesh. It goes wherever the error flatters
the cost. An RFID tag matched to its chip through a gap of 0.2 mm is the
typical case: the gap's coupling is what the mesh gets least right, and
the search pushed the gap to its bound.

## What others do

- **HFSS** refines its mesh at every point until the result stops
  changing: reliable, and two or three solves a point.
- **CST** reruns the best point at the end, if the user asks, and leaves
  the comparison to the user.
- **Space mapping** (Bandler, 1994 on) is the standard answer in
  microwave design: a cheap coarse model is corrected by a few fine
  evaluations, so the search runs on the coarse model but aims at the
  fine one. Its simplest form, *output space mapping*, adds to the
  coarse response the difference fine − coarse measured at the last
  fine point.

## Design

An optimization may name a second setup to **verify** on: the same
project with a finer mesh, or anything else the user trusts more. The
study runs its points on its own setup as before, and reruns some of
them on the verify setup.

- **Which points.** Once a batch is scored, its `count` best points (1
  by default), by corrected cost, are verified if they beat the best
  verified cost; the first batch's best always is. A client's own
  points are considered as they are scored. The search does not wait for
  a verification: it is queued ahead of the next batch and runs beside
  it, and its correction applies from when it ends.
- **Correction.** At a verified point each goal's values were measured
  twice. Their difference, fine − coarse, value by value where both runs
  measured the same number of values, or as one mean shift otherwise, is
  added to every later point's coarse values before they are scored; the
  difference is taken from the verified point nearest in the unit box of
  the bounds (with no search, the latest). The algorithm is told the
  corrected cost. A point's record keeps its coarse report and the
  corrected cost, so how far the coarse mesh was off shows.
- **Best.** Only a verified point can be the study's best, by its fine
  cost.
- **Stop.** A study whose goals all hold a target (`below`, `above`,
  `equal`) has nothing to gain past a cost of 0, so it finishes once a
  point meets every goal: verified, when it verifies. This holds without
  verifying too.
- **Budget.** Verifications are not counted in it; each is a part of
  the study's job like its points.

## Decisions

- Output space mapping, not input space mapping or surrogates: it needs
  no extra coarse runs, works with any goal, and is a few lines over the
  goals' values. A point's correction is taken from the nearest verified
  point, not the last, so a search that moves back is corrected by what
  was measured there.
- Each goal's values are kept beside its report (`values`), only in
  verified points' records once their batch is considered, to keep the
  record small.
