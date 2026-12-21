/**
 * Ways to look at complex values over frequency, as RF tools offer them:
 * magnitude in dB or linear, phase wrapped or unwrapped, real and imaginary
 * parts, group delay, and for reflection coefficients VSWR, impedance and
 * the Smith chart. The complex-plane views (polar, Smith) are drawn by
 * their own chart; the others are curves over frequency.
 */

import type { NpyArray } from '$lib/api/npy';

export type ComplexView =
    | 'db'
    | 'linear'
    | 'phase'
    | 'unwrapped'
    | 're'
    | 'im'
    | 'reim'
    | 'group_delay'
    | 'vswr'
    | 'impedance'
    | 'polar'
    | 'smith';

export const viewLabels: Record<ComplexView, string> = {
    db: 'Magnitude (dB)',
    linear: 'Magnitude (linear)',
    phase: 'Phase',
    unwrapped: 'Phase (unwrapped)',
    re: 'Real part',
    im: 'Imaginary part',
    reim: 'Complex',
    group_delay: 'Group delay',
    vswr: 'VSWR',
    impedance: 'Impedance',
    polar: 'Polar',
    smith: 'Smith chart'
};

/** Views of any complex quantity over frequency. */
export const generalViews: ComplexView[] = [
    'db',
    'linear',
    'phase',
    'unwrapped',
    're',
    'im',
    'reim',
    'group_delay',
    'polar'
];

/** Views of S-parameters: the general ones and the Smith chart; VSWR and
 * impedance too when every curve is a reflection. */
export function scatteringViews(reflections: boolean): ComplexView[] {
    return [...generalViews, ...(reflections ? (['vswr', 'impedance'] as const) : []), 'smith'];
}

export function isPlane(view: ComplexView): view is 'polar' | 'smith' {
    return view === 'polar' || view === 'smith';
}

/** Complex values split into parts. */
export interface ComplexSeries {
    re: Float64Array;
    im: Float64Array;
}

/** `count` values of an interleaved complex array, from `offset` by `stride`. */
export function series(
    array: NpyArray,
    offset = 0,
    count = array.data.length / 2,
    stride = 1
): ComplexSeries {
    const re = new Float64Array(count);
    const im = new Float64Array(count);
    for (let index = 0; index < count; index++) {
        const at = 2 * (offset + index * stride);
        re[index] = array.data[at];
        im[index] = array.data[at + 1];
    }
    return { re, im };
}

/** Phase in radians with the 2π jumps between neighbors removed. */
export function unwrap(phase: ArrayLike<number>): Float64Array {
    const out = new Float64Array(phase.length);
    let offset = 0;
    for (let index = 0; index < phase.length; index++) {
        if (index > 0) {
            const step = phase[index] + offset - out[index - 1];
            offset -= 2 * Math.PI * Math.round(step / (2 * Math.PI));
        }
        out[index] = phase[index] + offset;
    }
    return out;
}

/** −dφ/dω in seconds, by central differences of the unwrapped phase over
 * `frequencies` (Hz); one-sided at the ends. */
export function groupDelay(values: ComplexSeries, frequencies: ArrayLike<number>): Float64Array {
    const count = values.re.length;
    const phase = unwrap(Array.from(values.re, (re, i) => Math.atan2(values.im[i], re)));
    const out = new Float64Array(count);
    if (count < 2) return out;
    for (let index = 0; index < count; index++) {
        const low = Math.max(0, index - 1);
        const high = Math.min(count - 1, index + 1);
        const df = frequencies[high] - frequencies[low];
        out[index] = df === 0 ? NaN : -(phase[high] - phase[low]) / (2 * Math.PI * df);
    }
    return out;
}

/** (1 + |Γ|) / (1 − |Γ|); not finite where |Γ| reaches 1. */
export function vswr(values: ComplexSeries): Float64Array {
    return values.re.map((re, i) => {
        const magnitude = Math.hypot(re, values.im[i]);
        return magnitude < 1 ? (1 + magnitude) / (1 - magnitude) : NaN;
    });
}

/** Z = Z₀ (1 + Γ) / (1 − Γ), the impedance a reflection coefficient Γ
 * referred to `reference` (Ω) stands for. */
export function impedance(
    values: ComplexSeries,
    reference: number | { re: number; im: number } | ComplexSeries
): ComplexSeries {
    // As power waves against R: Z = (R* + S R) / (1 − S); R real gives R (1 + S) / (1 − S).
    // A series gives R at each frequency.
    const at = (i: number): [number, number] =>
        typeof reference === 'number'
            ? [reference, 0]
            : typeof reference.re === 'number'
              ? [reference.re, reference.im as number]
              : [(reference.re as ArrayLike<number>)[i], (reference.im as ArrayLike<number>)[i]];
    const count = values.re.length;
    const re = new Float64Array(count);
    const im = new Float64Array(count);
    for (let i = 0; i < count; i++) {
        const [r, x] = at(i);
        const [s, t] = [values.re[i], values.im[i]];
        const [a, b] = [r + s * r - t * x, -x + s * x + t * r];
        const [c, d] = [1 - s, -t];
        const denominator = c * c + d * d;
        re[i] = denominator === 0 ? NaN : (a * c + b * d) / denominator;
        im[i] = denominator === 0 ? NaN : (b * c - a * d) / denominator;
    }
    return { re, im };
}

/** A real view of complex values; `NaN` where it has no value. */
export function realView(
    view: Exclude<ComplexView, 'reim' | 'impedance' | 'polar' | 'smith'>,
    values: ComplexSeries,
    frequencies: ArrayLike<number>
): Float64Array {
    const { re, im } = values;
    switch (view) {
        case 'db':
            // Floored, so exact zeros stay on the chart.
            return re.map((value, i) => Math.max(-300, 20 * Math.log10(Math.hypot(value, im[i]))));
        case 'linear':
            return re.map((value, i) => Math.hypot(value, im[i]));
        case 'phase':
            return re.map((value, i) => (Math.atan2(im[i], value) * 180) / Math.PI);
        case 'unwrapped':
            return unwrap(re.map((value, i) => Math.atan2(im[i], value))).map(
                (value) => (value * 180) / Math.PI
            );
        case 're':
            return re.slice();
        case 'im':
            return im.slice();
        case 'group_delay':
            return groupDelay(values, frequencies);
        case 'vswr':
            return vswr(values);
    }
}
