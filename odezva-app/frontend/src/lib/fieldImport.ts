import type { FieldData } from '$lib/generated/editor/models';

/** A probe's time signal: samples every `step` from `start`, s. */
export interface Recorded {
    start: number;
    step: number;
    values: ArrayLike<number>;
}

/** `values` at the fractional index `at` by Catmull–Rom cubics, 0 beyond the ends, as the solver reads samples. */
function interpolate(values: ArrayLike<number>, at: number): number {
    const last = values.length - 1;
    if (!(at >= 0 && at <= last)) return 0;
    const index = Math.min(Math.floor(at), Math.max(values.length - 2, 0));
    const t = at - index;
    const sample = (i: number) => (i >= 0 && i < values.length ? values[i] : 0);
    const [p0, p1, p2, p3] = [
        sample(index - 1),
        sample(index),
        sample(index + 1),
        sample(index + 2)
    ];
    return (
        p1 +
        0.5 * t * (p2 - p0 + t * (2 * p0 - 5 * p1 + 4 * p2 - p3 + t * (3 * (p1 - p2) + p3 - p0)))
    );
}

/** The signal at `time`, s. */
export function valueAt(signal: Recorded, time: number): number {
    return interpolate(signal.values, (time - signal.start) / signal.step);
}

/**
 * A field source's data from recorded components, each `null` when not recorded (zero):
 * the times of the first E component recorded, or else of the first H one, with every
 * other component moved onto them.
 */
export function fieldData(
    e: [Recorded | null, Recorded | null],
    h: [Recorded | null, Recorded | null]
): FieldData {
    const base = [...e, ...h].find((signal) => signal !== null);
    if (!base) throw new Error('Choose at least one recorded component.');
    const count = base.values.length;
    const times = Array.from({ length: count }, (_, n) => base.start + n * base.step);
    const component = (signal: Recorded | null) =>
        signal === null ? times.map(() => 0) : times.map((time) => valueAt(signal, time));
    const [ex, ey, hx, hy] = [...e, ...h].map(component);
    return {
        start: base.start,
        step: base.step,
        e: times.map((_, n) => [ex[n], ey[n]]),
        h: times.map((_, n) => [hx[n], hy[n]])
    };
}

/** The largest |E| in the data, V/m. */
export function peakField(data: FieldData): number {
    return data.e.reduce((peak, [x, y]) => Math.max(peak, Math.hypot(x, y)), 0);
}
