"""c13's references: Z0 and εeff of a zero-thickness strip in its PEC box,
quasi-static, by finite differences of div(ε grad φ) = 0 on three grids and
Richardson. The strip's edges make every grid method converge at first
order here, this one too.

    python3 references/strip_static.py stripline|microstrip
"""
import sys

import numpy as np
import scipy.sparse as sp
import scipy.sparse.linalg as sl

C0 = 299792458.0
EPS0 = 8.8541878128e-12


def capacitance(width, height, substrate, eps, half, at, h):
    """C/ε0 per unit length of a strip of half-width `half` at height `at`
    in a box `width` × `height` (m), the substrate εr `eps` below
    `substrate`, on a grid of step `h`."""
    nx, ny = int(round(width / h)), int(round(height / h))
    x = -width / 2 + np.arange(nx + 1) * h
    yc = (np.arange(ny) + 0.5) * h
    cells = np.where(yc < substrate, eps, 1.0)[None, :].repeat(nx, 0)
    fixed = np.zeros((nx + 1, ny + 1), bool)
    value = np.zeros((nx + 1, ny + 1))
    fixed[0, :] = fixed[-1, :] = fixed[:, 0] = fixed[:, -1] = True
    j = int(round(at / h))
    strip = np.abs(x) <= half + 1e-12
    fixed[strip, j] = True
    value[strip, j] = 1.0
    # Each edge's ε: the mean of the two cells beside it, half at the box.
    ex = np.zeros((nx, ny + 1))
    ex[:, 1:-1] = 0.5 * (cells[:, :-1] + cells[:, 1:])
    ex[:, 0], ex[:, -1] = 0.5 * cells[:, 0], 0.5 * cells[:, -1]
    ey = np.zeros((nx + 1, ny))
    ey[1:-1, :] = 0.5 * (cells[:-1, :] + cells[1:, :])
    ey[0, :], ey[-1, :] = 0.5 * cells[0, :], 0.5 * cells[-1, :]
    free = ~fixed
    index = -np.ones((nx + 1, ny + 1), int)
    index[free] = np.arange(free.sum())
    rows, cols, data = [], [], []
    rhs = np.zeros(free.sum())
    for i, k in zip(*np.nonzero(free)):
        row = index[i, k]
        diagonal = 0.0
        for ni, nk, w in ((i + 1, k, ex[i, k]), (i - 1, k, ex[i - 1, k]),
                          (i, k + 1, ey[i, k]), (i, k - 1, ey[i, k - 1])):
            diagonal += w
            if fixed[ni, nk]:
                rhs[row] += w * value[ni, nk]
            else:
                rows.append(row)
                cols.append(index[ni, nk])
                data.append(-w)
        rows.append(row)
        cols.append(row)
        data.append(diagonal)
    matrix = sp.csc_matrix((data, (rows, cols)), shape=(len(rhs), len(rhs)))
    phi = value.copy()
    phi[free] = sl.spsolve(matrix, rhs)
    return (ex * np.diff(phi, axis=0) ** 2).sum() + (ey * np.diff(phi, axis=1) ** 2).sum()


def line(width, height, substrate, eps, half, at, steps=(0.1e-3, 0.05e-3, 0.025e-3)):
    """Z0 (Ω) and εeff per grid, and their Richardson limits and orders."""
    rows = []
    for h in steps:
        c = capacitance(width, height, substrate, eps, half, at, h)
        c0 = capacitance(width, height, substrate, 1.0, half, at, h)
        rows.append((1 / (C0 * EPS0 * np.sqrt(c * c0)), c / c0))
    limits = []
    for values in zip(*rows):
        a, b, c = values
        order = np.log(abs((a - b) / (b - c))) / np.log(2) if b != c else float("inf")
        limits.append((c + (c - b) / (2 ** order - 1) if np.isfinite(order) else c, order))
    return rows, limits


if __name__ == "__main__":
    kind = sys.argv[1]
    if kind == "stripline":
        rows, limits = line(20e-3, 3e-3, 3e-3, 2.2, 1e-3, 1.5e-3)
    else:
        rows, limits = line(30e-3, 10e-3, 1.6e-3, 4.4, 1.5e-3, 1.6e-3)
    for h, (z, e) in zip((0.1, 0.05, 0.025), rows):
        print(f"h {h} mm: Z0 {z:.4f} Ω, εeff {e:.5f}")
    (z, pz), (e, pe) = limits
    print(f"limit: Z0 {z:.4f} Ω (order {pz:.2f}), εeff {e:.5f} (order {pe:.2f})")
