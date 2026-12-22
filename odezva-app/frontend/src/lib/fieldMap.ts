import type { NpyArray } from '$lib/api/npy';
import { colormapTable, TABLE_SIZE, type ColormapId } from '$lib/colormaps';
import { vectorColor, type VectorColormapId } from '$lib/vectorColormaps';

/** A field component, the magnitude of the whole vector, or the vector itself, colored by
 * all three components. */
export type MapComponent = 'x' | 'y' | 'z' | 'magnitude' | 'vector';

/** What a map shows of complex values: with `peak` and `rms` the largest and
 * the root-mean-square value over a period. */
export type MapPart = 're' | 'im' | 'abs' | 'peak' | 'rms';

/**
 * Whether a result is a 2D map: x–z grid arrays, at least two points along
 * each, and values shaped `[nx, nz]`, or `[times, nx, nz]` for a series
 * (`frames`). A single line of points is plotted as a line instead.
 */
export function isMap2d(arrays: Record<string, NpyArray>, frames = false): boolean {
    const field = arrays.x ?? arrays.y ?? arrays.z ?? arrays.values;
    return !!field && isMap2dShape(arrays, field.shape, frames);
}

/** As {@link isMap2d}, for values of `shape` not fetched yet. */
export function isMap2dShape(
    grid: Record<string, NpyArray>,
    fieldShape: number[],
    frames = false
): boolean {
    const x = grid['grid.x'];
    const z = grid['grid.z'];
    if (!x || !z) return false;
    const shape = frames ? fieldShape.slice(1) : fieldShape;
    return (
        fieldShape.length === (frames ? 3 : 2) &&
        shape[0] >= 2 &&
        shape[1] >= 2 &&
        shape[0] === x.data.length &&
        shape[1] === z.data.length
    );
}

/** Frame `index` of a `[times, ...]` series, shaped as one snapshot. */
export function frameOf(array: NpyArray, index: number): NpyArray {
    const size = array.shape.slice(1).reduce((product, n) => product * n, 1);
    const width = size * (array.complex ? 2 : 1);
    return {
        shape: array.shape.slice(1),
        complex: array.complex,
        data: array.data.subarray(index * width, (index + 1) * width)
    };
}

/**
 * A series at a fractional frame `position`, blended linearly between the
 * two frames around it; a whole position is that frame itself.
 */
export function frameAtPosition(array: NpyArray, position: number): NpyArray {
    const count = array.shape[0] ?? 0;
    const low = Math.min(Math.max(Math.floor(position), 0), Math.max(count - 1, 0));
    const fraction = position - low;
    if (fraction <= 0 || low + 1 >= count) return frameOf(array, low);
    const [a, b] = [frameOf(array, low).data, frameOf(array, low + 1).data];
    const data = new Float64Array(a.length);
    for (let i = 0; i < a.length; i++) data[i] = a[i] + fraction * (b[i] - a[i]);
    return { shape: array.shape.slice(1), complex: array.complex, data };
}

/** Each field component a series has, at a fractional frame `position`. */
export function framesAtPosition(
    fields: Partial<Record<'x' | 'y' | 'z', NpyArray>>,
    position: number
): Partial<Record<'x' | 'y' | 'z', NpyArray>> {
    const out: Partial<Record<'x' | 'y' | 'z', NpyArray>> = {};
    for (const c of ['x', 'y', 'z'] as const) {
        const field = fields[c];
        if (field) out[c] = frameAtPosition(field, position);
    }
    return out;
}

/** The time at a fractional frame `position` of `times`. */
export function timeAtPosition(times: ArrayLike<number>, position: number): number {
    const low = Math.min(Math.max(Math.floor(position), 0), Math.max(times.length - 1, 0));
    const fraction = position - low;
    if (fraction <= 0 || low + 1 >= times.length) return times[low];
    return times[low] + fraction * (times[low + 1] - times[low]);
}

/** Frame `index` of each field component a series has. */
export function framesAt(
    fields: Partial<Record<'x' | 'y' | 'z', NpyArray>>,
    index: number
): Partial<Record<'x' | 'y' | 'z', NpyArray>> {
    const out: Partial<Record<'x' | 'y' | 'z', NpyArray>> = {};
    for (const c of ['x', 'y', 'z'] as const) {
        const field = fields[c];
        if (field) out[c] = frameOf(field, index);
    }
    return out;
}

/** Whether any value is negative, so a map colors it about zero. */
export function signed(values: ArrayLike<number>): boolean {
    for (let i = 0; i < values.length; i++) if (values[i] < 0) return true;
    return false;
}

/** The letter of a field by its unit when nothing else names it: E for V/m, H for A/m. */
export function fieldSymbol(unit: string): string {
    return unit === 'V/m' ? 'E' : unit === 'A/m' ? 'H' : '';
}

/**
 * The values a map shows, in the components' `[nx, nz]` order; real arrays
 * have no imaginary part. The magnitude is √(Σ|c|²) for `re`, `im` and
 * `abs`; over a period its peak and RMS. With E = a + jb, |E(t)|² swings
 * about (A + B)/2 by √(((A − B)/2)² + C²), where A = a·a, B = b·b and
 * C = a·b; a component's peak is its |·| and its RMS |·|/√2.
 */
export function mapValues(
    fields: Partial<Record<'x' | 'y' | 'z', NpyArray>>,
    component: MapComponent,
    part: MapPart
): Float64Array {
    const parts = (field: NpyArray, i: number): [number, number] =>
        field.complex ? [field.data[2 * i], field.data[2 * i + 1]] : [field.data[i], 0];
    const size = (field: NpyArray) => field.data.length / (field.complex ? 2 : 1);
    // The whole vector's values are its length: of its real or imaginary part, else as the
    // magnitude's.
    if (component === 'magnitude' || component === 'vector') {
        const present = (['x', 'y', 'z'] as const).flatMap((c) => (fields[c] ? [fields[c]] : []));
        const n = present[0] ? size(present[0]) : 0;
        const [a, b, c] = [new Float64Array(n), new Float64Array(n), new Float64Array(n)];
        for (const field of present)
            for (let i = 0; i < n; i++) {
                const [re, im] = parts(field, i);
                a[i] += re * re;
                b[i] += im * im;
                c[i] += re * im;
            }
        return a.map((_, i) => {
            const mean = (a[i] + b[i]) / 2;
            if (component === 'vector' && part === 're') return Math.sqrt(a[i]);
            if (component === 'vector' && part === 'im') return Math.sqrt(b[i]);
            if (part === 'rms') return Math.sqrt(mean);
            if (part === 'peak') return Math.sqrt(mean + Math.hypot((a[i] - b[i]) / 2, c[i]));
            return Math.sqrt(a[i] + b[i]);
        });
    }
    const field = fields[component];
    if (!field) return new Float64Array();
    const out = new Float64Array(size(field));
    for (let i = 0; i < out.length; i++) {
        const [re, im] = parts(field, i);
        out[i] =
            part === 're'
                ? re
                : part === 'im'
                  ? im
                  : part === 'rms'
                    ? Math.hypot(re, im) / Math.SQRT2
                    : Math.hypot(re, im);
    }
    return out;
}

/**
 * The field at phase `degrees` of its period, Re{c·e^{jφ}} of each phasor c
 * (the solver's transforms are Σ x e^{−jωt}, so φ = ωt); the magnitude is
 * that of the whole vector at that instant. φ = 0° gives the real part,
 * φ = −90° the imaginary one.
 */
export function phaseValues(
    fields: Partial<Record<'x' | 'y' | 'z', NpyArray>>,
    component: MapComponent,
    degrees: number
): Float64Array {
    const angle = (degrees * Math.PI) / 180;
    const [cos, sin] = [Math.cos(angle), Math.sin(angle)];
    const at = (field: NpyArray, i: number) =>
        field.complex ? field.data[2 * i] * cos - field.data[2 * i + 1] * sin : field.data[i] * cos;
    const size = (field: NpyArray) => field.data.length / (field.complex ? 2 : 1);
    if (component === 'magnitude' || component === 'vector') {
        const present = (['x', 'y', 'z'] as const).flatMap((c) => (fields[c] ? [fields[c]] : []));
        const out = new Float64Array(present[0] ? size(present[0]) : 0);
        for (const field of present)
            for (let i = 0; i < out.length; i++) out[i] += at(field, i) ** 2;
        return out.map(Math.sqrt);
    }
    const field = fields[component];
    if (!field) return new Float64Array();
    const out = new Float64Array(size(field));
    for (let i = 0; i < out.length; i++) out[i] = at(field, i);
    return out;
}

/** The phases of a period's frames, in degrees: `count` steps from 0°, 360° left out as it is 0° again. */
export function phases(count: number): Float64Array {
    return Float64Array.from({ length: count }, (_, k) => (360 * k) / count);
}

/**
 * The color range of a map: from zero for |·|, symmetric about zero
 * otherwise, up to the 99th percentile of |value|. A feed's gap or a
 * sheet's edge holds a near-singular spike that would leave the rest at
 * one color; the hottest hundredth takes the top color instead.
 */
export function mapRange(values: ArrayLike<number>, diverging: boolean): [number, number] {
    const magnitudes = new Float64Array(values.length);
    let count = 0;
    for (let i = 0; i < values.length; i++) {
        const value = Math.abs(values[i]);
        // A diverged value would turn the whole range into NaN or ∞.
        if (Number.isFinite(value)) magnitudes[count++] = value;
    }
    const finite = magnitudes.subarray(0, count).sort();
    let max = count ? finite[Math.ceil(0.99 * (count - 1))] : 0;
    if (max === 0 && count) max = finite[count - 1];
    if (max === 0) max = 1;
    return diverging ? [-max, max] : [0, max];
}

/** The index of the coordinate nearest `value` in ascending `coords`. */
export function nearest(coords: ArrayLike<number>, value: number): number {
    let low = 0;
    let high = coords.length - 1;
    if (high < 0) return -1;
    while (high - low > 1) {
        const mid = (low + high) >> 1;
        if (coords[mid] <= value) low = mid;
        else high = mid;
    }
    return Math.abs(coords[high] - value) < Math.abs(coords[low] - value) ? high : low;
}

/** The nearest coordinate's index for each of `pixels` pixel centers spread over
 * [start, end]. */
export function pixelIndices(
    coords: ArrayLike<number>,
    start: number,
    end: number,
    pixels: number
): Int32Array {
    return Int32Array.from({ length: pixels }, (_, p) =>
        nearest(coords, start + ((p + 0.5) / pixels) * (end - start))
    );
}

/** For each of `pixels` pixel centers spread over [start, end], the grid
 * point at or below it along the ascending `coords` and the share of the
 * next one, 0–1, for linear interpolation. */
export function pixelBrackets(
    coords: ArrayLike<number>,
    start: number,
    end: number,
    pixels: number
): { index: Int32Array; weight: Float32Array } {
    const index = new Int32Array(pixels);
    const weight = new Float32Array(pixels);
    const n = coords.length;
    for (let p = 0; p < pixels; p++) {
        const at = start + ((p + 0.5) / pixels) * (end - start);
        if (n < 2 || at <= coords[0]) continue;
        if (at >= coords[n - 1]) {
            index[p] = n - 1;
            continue;
        }
        let low = 0;
        let high = n - 1;
        while (high - low > 1) {
            const middle = (low + high) >> 1;
            if (coords[middle] <= at) low = middle;
            else high = middle;
        }
        index[p] = low;
        weight[p] = (at - coords[low]) / (coords[low + 1] - coords[low] || 1);
    }
    return { index, weight };
}

/** The value of a `[nx, nz]` map at (`a`, `b`), as its pixel there shows it: the nearest
 * node's, or with `smooth` blended linearly among the four around it of `region` (all four
 * without `regions`), else the nearest one of it; NaN if no node near has it. */
export function valueAt(
    values: ArrayLike<number>,
    x: ArrayLike<number>,
    z: ArrayLike<number>,
    a: number,
    b: number,
    smooth: boolean,
    regions: ArrayLike<number> | null = null,
    region: number | null = null
): number {
    const nz = z.length;
    const near = nearest(x, a) * nz + nearest(z, b);
    const own = (node: number) => !regions || region === null || regions[node] === region;
    if (smooth && x.length > 1 && nz > 1) {
        const [i, s] = bracket(x, a);
        const [k, t] = bracket(z, b);
        let sum = 0;
        let weights = 0;
        for (const [node, weight] of [
            [i * nz + k, (1 - s) * (1 - t)],
            [(i + 1) * nz + k, s * (1 - t)],
            [i * nz + k + 1, (1 - s) * t],
            [(i + 1) * nz + k + 1, s * t]
        ]) {
            if (!own(node) || !Number.isFinite(values[node])) continue;
            sum += weight * values[node];
            weights += weight;
        }
        if (weights > 1e-9) return sum / weights;
    }
    return own(near) ? values[near] : NaN;
}

/** The index of the coordinate at or below `value` in ascending `coords`, one short of the
 * last, and how far `value` is toward the next, 0–1. */
function bracket(coords: ArrayLike<number>, value: number): [number, number] {
    const n = coords.length;
    if (value <= coords[0]) return [0, 0];
    if (value >= coords[n - 1]) return [n - 2, 1];
    let low = 0;
    let high = n - 1;
    while (high - low > 1) {
        const middle = (low + high) >> 1;
        if (coords[middle] <= value) low = middle;
        else high = middle;
    }
    return [low, (value - coords[low]) / (coords[low + 1] - coords[low] || 1)];
}

/** A map colored by a whole vector: its components at each node, as the values, and the
 * colors; the range's top takes full color. */
export type VectorColors = Partial<Record<'x' | 'y' | 'z', ArrayLike<number>>> & {
    colors: VectorColormapId;
};

/** RGBA pixels of a `[nx, nz]` map, `width` by `height`, x to the right and z up.
 * Each pixel takes the nearest grid point, so uneven grids keep their geometry,
 * or with `smooth` the values interpolated linearly between the four around it;
 * one that is not finite makes the pixel take the nearest. With `regions`, each
 * node's material id, a pixel blends only nodes of its own material, since the
 * field jumps between materials, and one whose material is in `blank`
 * (conductors) stays transparent. A pixel's material is its nearest node's, or
 * with `pixelRegions` (one per pixel, rows from the top) the geometry's there,
 * so a coarse grid does not square off round objects; a pixel with no node of
 * its material around it takes the nearest such node within two. */
export function rasterize(
    values: ArrayLike<number>,
    x: ArrayLike<number>,
    z: ArrayLike<number>,
    width: number,
    height: number,
    range: [number, number],
    colormap: ColormapId,
    dark: boolean,
    smooth = false,
    regions: ArrayLike<number> | null = null,
    blank: ReadonlySet<number> | null = null,
    pixelRegions: ArrayLike<number> | null = null,
    vector: VectorColors | null = null
): Uint8ClampedArray<ArrayBuffer> {
    const table = colormapTable(colormap, dark);
    const last = TABLE_SIZE - 1;
    const nx = x.length;
    const nz = z.length;
    const columns = pixelIndices(x, x[0], x[nx - 1], width);
    const rows = pixelIndices(z, z[nz - 1], z[0], height);
    const across = smooth ? pixelBrackets(x, x[0], x[nx - 1], width) : null;
    const up = smooth ? pixelBrackets(z, z[nz - 1], z[0], height) : null;
    const brackets =
        across && up
            ? { across, up }
            : regions && pixelRegions
              ? {
                    across: pixelBrackets(x, x[0], x[nx - 1], width),
                    up: pixelBrackets(z, z[nz - 1], z[0], height)
                }
              : null;
    /** The value of the node of `region` nearest to the pixel, among the 4 × 4
     * around it; undefined when none is. */
    const nearestOf = (
        values: ArrayLike<number>,
        c: number,
        r: number,
        region: number
    ): number | undefined => {
        if (!regions || !brackets) return undefined;
        const i0 = brackets.across.index[c];
        const k0 = brackets.up.index[r];
        const px = x[i0] + brackets.across.weight[c] * ((x[Math.min(i0 + 1, nx - 1)] ?? 0) - x[i0]);
        const pz = z[k0] + brackets.up.weight[r] * ((z[Math.min(k0 + 1, nz - 1)] ?? 0) - z[k0]);
        let best: number | undefined;
        let distance = Infinity;
        for (let i = Math.max(i0 - 1, 0); i <= Math.min(i0 + 2, nx - 1); i++) {
            for (let k = Math.max(k0 - 1, 0); k <= Math.min(k0 + 2, nz - 1); k++) {
                const at = i * nz + k;
                if (regions[at] !== region) continue;
                const d = (x[i] - px) ** 2 + (z[k] - pz) ** 2;
                if (d < distance) [distance, best] = [d, values[at]];
            }
        }
        return best;
    };
    // A pixel blends only nodes of its own material.
    const value = (
        values: ArrayLike<number>,
        c: number,
        r: number,
        region: number | null
    ): number => {
        const node = columns[c] * nz + rows[r];
        const own = region === null || !regions || regions[node] === region;
        const nearest = own ? values[node] : (nearestOf(values, c, r, region) ?? values[node]);
        if (!across || !up) return nearest;
        const i = across.index[c];
        const k = up.index[r];
        const i1 = Math.min(i + 1, nx - 1);
        const k1 = Math.min(k + 1, nz - 1);
        const wx = across.weight[c];
        const wz = up.weight[r];
        // The four corners written out: arrays or closures per pixel would cost more than
        // the blend.
        const a00 = i * nz + k;
        const a10 = i1 * nz + k;
        const a01 = i * nz + k1;
        const a11 = i1 * nz + k1;
        let w00 = (1 - wx) * (1 - wz);
        let w10 = wx * (1 - wz);
        let w01 = (1 - wx) * wz;
        let w11 = wx * wz;
        if (regions && region !== null) {
            if (regions[a00] !== region) w00 = 0;
            if (regions[a10] !== region) w10 = 0;
            if (regions[a01] !== region) w01 = 0;
            if (regions[a11] !== region) w11 = 0;
        }
        let sum = 0;
        if (w00) sum += w00 * values[a00];
        if (w10) sum += w10 * values[a10];
        if (w01) sum += w01 * values[a01];
        if (w11) sum += w11 * values[a11];
        const total = w00 + w10 + w01 + w11;
        const blended = sum / total;
        return total > 0 && Number.isFinite(blended) ? blended : nearest;
    };
    const span = range[1] - range[0] || 1;
    const out = new Uint8ClampedArray(width * height * 4);
    for (let r = 0; r < height; r++) {
        for (let c = 0; c < width; c++) {
            const at = 4 * (r * width + c);
            const drawn = pixelRegions ? pixelRegions[r * width + c] : NaN;
            const region = regions
                ? Number.isFinite(drawn)
                    ? drawn
                    : regions[columns[c] * nz + rows[r]]
                : null;
            // Conductors hold no field: left clear for the structure to show.
            if (region !== null && blank?.has(region)) continue;
            if (vector) {
                const [vx, vy, vz] = (['x', 'y', 'z'] as const).map((axis) => {
                    const of = vector[axis];
                    const v = of ? value(of, c, r, region) : 0;
                    return Number.isFinite(v) ? v : 0;
                });
                const rgb = vectorColor(vx, vy, vz, range[1], vector.colors, dark);
                out[at] = rgb[0];
                out[at + 1] = rgb[1];
                out[at + 2] = rgb[2];
                out[at + 3] = 255;
                continue;
            }
            const t = (value(values, c, r, region) - range[0]) / span;
            const entry =
                3 * Math.round(Math.min(Math.max(Number.isFinite(t) ? t : 0, 0), 1) * last);
            out[at] = table[entry];
            out[at + 1] = table[entry + 1];
            out[at + 2] = table[entry + 2];
            out[at + 3] = 255;
        }
    }
    return out;
}

/** The largest box of the extents' aspect within `maxWidth` by `maxHeight`. */
export function fitAspect(
    spanX: number,
    spanZ: number,
    maxWidth: number,
    maxHeight: number
): { width: number; height: number } {
    if (!(spanX > 0 && spanZ > 0)) return { width: maxWidth, height: maxHeight };
    const scale = Math.min(maxWidth / spanX, maxHeight / spanZ);
    return {
        width: Math.max(1, Math.round(spanX * scale)),
        height: Math.max(1, Math.round(spanZ * scale))
    };
}

/** Round tick values within [min, max], about `count` of them. */
export function ticks(min: number, max: number, count = 5): number[] {
    if (!(max > min)) return [min];
    const raw = (max - min) / count;
    const power = 10 ** Math.floor(Math.log10(raw));
    const step = ([1, 2, 5, 10].find((m) => m * power >= raw) ?? 10) * power;
    const out: number[] = [];
    for (let i = Math.ceil(min / step - 1e-9); i * step <= max + step * 1e-9; i++) {
        out.push(Number((i * step).toPrecision(12)) || 0);
    }
    return out;
}
