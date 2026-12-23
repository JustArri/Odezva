"""Mode matching for H-plane discontinuities in rectangular waveguide.

Every guide has the same height and no field varies along it, so only TE_m0
modes take part: E_y = sin(mπx/a). A step joins a guide of width a1 to a
narrower one of width a2 whose walls lie at x0 and x0 + a2 inside the
first. E vanishes on the larger guide's wall around the aperture and is
continuous across it, and H_x is continuous on the aperture; projecting
the first onto the larger guide's modes and the second onto the smaller
one's gives the step's generalized scattering matrix. Sections of guide
cascade by Redheffer's star product.

Amplitudes are of E, each mode normalized to unit ∫e² dx over its guide;
`power_s` turns the fundamental's entries into power waves. The number of
modes in each guide follows its width (relative convergence), or the
solution does not converge to the right edge singularity.
"""

from functools import lru_cache

import numpy as np

C0 = 299_792_458.0
MU0 = 4e-7 * np.pi


class Guide:
    """A guide of width a (m) carrying modes m = 1..n."""

    def __init__(self, a, n):
        self.a, self.n = a, n
        self.m = np.arange(1, n + 1)

    def beta(self, f, eps_r=1.0):
        k2 = (2 * np.pi * f / C0) ** 2 * eps_r
        kc2 = (self.m * np.pi / self.a) ** 2
        # e^{-jβz}: an evanescent mode decays, β = −j|β|.
        return np.where(k2 >= kc2, np.sqrt(np.abs(k2 - kc2)), -1j * np.sqrt(np.abs(k2 - kc2)))

    def admittance(self, f, eps_r=1.0):
        return self.beta(f, eps_r) / (2 * np.pi * f * MU0)


@lru_cache(maxsize=None)
def gauss(points):
    return np.polynomial.legendre.leggauss(points)


def coupling(big, small, x0, points=2000):
    """X[m, n] = ∫ e_m(big) e_n(small) over the aperture."""
    x, w = gauss(points)
    x = x0 + (x + 1) * small.a / 2
    w = w * small.a / 2
    eb = np.sqrt(2 / big.a) * np.sin(np.outer(big.m, x) * np.pi / big.a)
    es = np.sqrt(2 / small.a) * np.sin(np.outer(small.m, x - x0) * np.pi / small.a)
    return (eb * w) @ es.T


def step(big, small, x0, f):
    """The GSM of a step from `big` (port 1) to `small` (port 2) at f.

    E: a1 + b1 = X (a2 + b2); H on the aperture: Xᵀ Y1 (a1 − b1) =
    Y2 (b2 − a2), with a the waves coming in and b those going out."""
    X = coupling(big, small, x0)
    y1, y2 = np.diag(big.admittance(f)), np.diag(small.admittance(f))
    xyx = X.T @ y1 @ X
    w = np.linalg.inv(y2 + xyx)
    s21 = 2 * w @ X.T @ y1
    s22 = w @ (y2 - xyx)
    s11 = X @ s21 - np.eye(big.n)
    s12 = X @ (np.eye(small.n) + s22)
    return (s11, s12, s21, s22)


def flip(s):
    s11, s12, s21, s22 = s
    return (s22, s21, s12, s11)


def line(guide, length, f):
    """A length of guide as a GSM."""
    p = np.diag(np.exp(-1j * guide.beta(f) * length))
    z = np.zeros_like(p)
    return (z, p, p, z)


def star(a, b):
    """Redheffer's star product: a's port 2 joined to b's port 1."""
    a11, a12, a21, a22 = a
    b11, b12, b21, b22 = b
    i = np.eye(a22.shape[0])
    u = np.linalg.inv(i - b11 @ a22)
    v = np.linalg.inv(i - a22 @ b11)
    return (a11 + a12 @ u @ b11 @ a21, a12 @ u @ b12, b21 @ v @ a21, b22 + b21 @ v @ a22 @ b12)


def cascade(parts):
    out = parts[0]
    for part in parts[1:]:
        out = star(out, part)
    return out


def power_s(s, first, last, f):
    """The fundamentals' 2 × 2 S-matrix in power waves."""
    y1, y2 = first.admittance(f)[0].real, last.admittance(f)[0].real
    s11, s12, s21, s22 = (x[0, 0] for x in s)
    # A mode carries ½|a|²Y.
    return np.array([[s11, s12 * np.sqrt(y1 / y2)], [s21 * np.sqrt(y2 / y1), s22]])


def modes(width, n_big, big):
    """The modes a guide of `width` takes against `n_big` in one of `big`."""
    return max(1, int(round(n_big * width / big)))


def h_plane_step(a1, a2, x0, f, n=60, length1=0.0, length2=0.0):
    """S of a step from width a1 to a2 (walls at x0, x0 + a2), the
    reference planes length1 before and length2 after it (m)."""
    big, small = Guide(a1, n), Guide(a2, modes(a2, n, a1))
    s = cascade([line(big, length1, f), step(big, small, x0, f), line(small, length2, f)])
    return power_s(s, big, small, f)


def irises(a, irises, f, n=60, length1=0.0, length2=0.0):
    """S of a guide of width a with centered irises in a row, each
    (aperture d, thickness t, the guide's length after it), the reference
    planes length1 before the first iris and length2 after the last's
    trailing length (m)."""
    big = Guide(a, n)
    parts = [line(big, length1, f)]
    for d, t, after in irises:
        small = Guide(d, modes(d, n, a))
        x0 = (a - d) / 2
        into = step(big, small, x0, f)
        parts += [into, line(small, t, f), flip(into), line(big, after, f)]
    parts.append(line(big, length2, f))
    return power_s(cascade(parts), big, big, f)
