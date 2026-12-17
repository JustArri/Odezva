import type { NpyArray } from '$lib/api/npy';

/** What a far-field view plots: a power ratio, a cross section or a field. */
export type FarQuantity =
    | 'directivity'
    | 'gain'
    | 'realized_gain'
    | 'rcs'
    | 'e_total'
    | 'e_theta'
    | 'e_phi';

export interface FarQuantityInfo {
    label: string;
    /** Whether it is a power: 10 log₁₀ in dB, else 20 log₁₀. */
    power: boolean;
    /** Its decibel unit, by the dimension of the pattern. */
    db: (twoD: boolean) => string;
    /** Its linear unit. */
    linear: (twoD: boolean) => string;
}

export const farQuantities: Record<FarQuantity, FarQuantityInfo> = {
    directivity: { label: 'Directivity', power: true, db: () => 'dBi', linear: () => '' },
    gain: { label: 'Gain', power: true, db: () => 'dBi', linear: () => '' },
    realized_gain: { label: 'Realized gain', power: true, db: () => 'dBi', linear: () => '' },
    rcs: {
        label: 'Radar cross section',
        power: true,
        db: (twoD) => (twoD ? 'dBm' : 'dBsm'),
        linear: (twoD) => (twoD ? 'm' : 'm²')
    },
    e_total: {
        label: '|E|',
        power: false,
        db: (twoD) => (twoD ? 'dB(V/√m)' : 'dBV'),
        linear: (twoD) => (twoD ? 'V/√m' : 'V')
    },
    e_theta: {
        label: '|Eθ|',
        power: false,
        db: (twoD) => (twoD ? 'dB(V/√m)' : 'dBV'),
        linear: (twoD) => (twoD ? 'V/√m' : 'V')
    },
    e_phi: {
        label: '|Eφ|',
        power: false,
        db: (twoD) => (twoD ? 'dB(V/√m)' : 'dBV'),
        linear: (twoD) => (twoD ? 'V/√m' : 'V')
    }
};

/** The quantities a result's arrays hold, in the order a view offers them. */
export function availableQuantities(arrays: Record<string, NpyArray>): FarQuantity[] {
    const order: FarQuantity[] = [
        'realized_gain',
        'gain',
        'directivity',
        'rcs',
        'e_total',
        'e_theta',
        'e_phi'
    ];
    return order.filter((quantity) => {
        if (quantity === 'e_total') return !!arrays.e_theta && !!arrays.e_phi;
        return !!arrays[quantity];
    });
}

/** The magnitudes of a complex array's values. */
function magnitudes(array: NpyArray): Float64Array {
    const out = new Float64Array(array.data.length / 2);
    for (let i = 0; i < out.length; i++) {
        out[i] = Math.hypot(array.data[2 * i], array.data[2 * i + 1]);
    }
    return out;
}

/** A quantity's linear values over the pattern's directions, θ-major. */
export function linearValues(
    arrays: Record<string, NpyArray>,
    quantity: FarQuantity
): Float64Array {
    switch (quantity) {
        case 'e_theta':
            return magnitudes(arrays.e_theta);
        case 'e_phi':
            return magnitudes(arrays.e_phi);
        case 'e_total': {
            const [a, b] = [magnitudes(arrays.e_theta), magnitudes(arrays.e_phi)];
            return a.map((value, i) => Math.hypot(value, b[i]));
        }
        default:
            return arrays[quantity].data;
    }
}

/** Values in dB: 10 log₁₀ of a power, 20 log₁₀ of a field; −∞ for 0. */
export function decibels(values: Float64Array, power: boolean): Float64Array {
    const factor = power ? 10 : 20;
    return values.map((value) => (value > 0 ? factor * Math.log10(value) : -Infinity));
}

/** A cut through a pattern: its angles in degrees and the values along them. */
export interface Cut {
    angles: number[];
    values: number[];
}

/**
 * A cut at constant φ (`phi`, degrees) through a 3D pattern of `theta` and `phi` in radians:
 * θ from 0 to 180° on the side of φ, then back to 0 on the opposite side, as angles from −180°
 * to 180°, the opposite side's negative. The nearest φ the grid has is taken.
 */
export function phiCut(
    theta: Float64Array,
    phi: Float64Array,
    values: Float64Array,
    angle: number
): Cut {
    const columns = phi.length;
    const nearest = (wanted: number) => {
        let best = 0;
        let distance = Infinity;
        phi.forEach((value, j) => {
            const off = Math.abs((((((value * 180) / Math.PI - wanted) % 360) + 540) % 360) - 180);
            if (off < distance) [best, distance] = [j, off];
        });
        return best;
    };
    const near = nearest(angle);
    const far = nearest(angle + 180);
    const angles: number[] = [];
    const out: number[] = [];
    for (let i = theta.length - 1; i > 0; i--) {
        angles.push((-theta[i] * 180) / Math.PI);
        out.push(values[i * columns + far]);
    }
    for (let i = 0; i < theta.length; i++) {
        angles.push((theta[i] * 180) / Math.PI);
        out.push(values[i * columns + near]);
    }
    return { angles, values: out };
}

/** A cut at constant θ (`angle`, degrees): φ around the circle, at the nearest θ of the grid. */
export function thetaCut(
    theta: Float64Array,
    phi: Float64Array,
    values: Float64Array,
    angle: number
): Cut {
    const columns = phi.length;
    let row = 0;
    theta.forEach((value, i) => {
        const off = Math.abs((value * 180) / Math.PI - angle);
        const best = Math.abs((theta[row] * 180) / Math.PI - angle);
        if (off < best) row = i;
    });
    const angles = Array.from(phi, (value) => (value * 180) / Math.PI);
    angles.push(360);
    const out = Array.from(values.subarray(row * columns, (row + 1) * columns));
    out.push(out[0]);
    return { angles, values: out };
}

/** A 2D pattern as a closed cut around the x–z plane. */
export function planeCut(theta: Float64Array, values: Float64Array): Cut {
    const angles = Array.from(theta, (value) => (value * 180) / Math.PI);
    const out = Array.from(values);
    angles.push(360);
    out.push(out[0]);
    return { angles, values: out };
}

/** The largest value and the direction (θ, φ in degrees) it points in. */
export function patternPeak(
    theta: Float64Array,
    phi: Float64Array,
    values: Float64Array
): { value: number; theta: number; phi: number } {
    let best = 0;
    values.forEach((value, i) => {
        if (value > values[best]) best = i;
    });
    const columns = phi.length;
    return {
        value: values[best],
        theta: (theta[Math.floor(best / columns)] * 180) / Math.PI,
        phi: (phi[best % columns] * 180) / Math.PI
    };
}

/** The width in degrees of a cut's main lobe where it is above its peak less 3 dB, if it falls
 * that far on both sides; `values` in dB. */
export function beamwidth(cut: Cut): number | null {
    let top = 0;
    cut.values.forEach((value, i) => {
        if (value > cut.values[top]) top = i;
    });
    const level = cut.values[top] - 3;
    const count = cut.values.length;
    const crossing = (step: 1 | -1): number | null => {
        for (let k = 1; k < count; k++) {
            const i = top + step * k;
            const previous = i - step;
            if (i < 0 || i >= count) return null;
            if (cut.values[i] <= level) {
                const [a, b] = [cut.values[previous], cut.values[i]];
                const share = Number.isFinite(b) && a !== b ? (a - level) / (a - b) : 1;
                return cut.angles[previous] + share * (cut.angles[i] - cut.angles[previous]);
            }
        }
        return null;
    };
    const [left, right] = [crossing(-1), crossing(1)];
    return left == null || right == null ? null : Math.abs(right - left);
}
