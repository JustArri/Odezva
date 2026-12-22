/**
 * Field lines of a vector field on a rectilinear node grid: RK4 steps of fixed length along
 * the field's direction, the field trilinear within each cell. A line stops at the volume's
 * edge, in a cell touching a skipped node (a conductor), where the field falls under a share
 * of its largest, or where it closes on itself. Seeds go where the field is strongest, each
 * only where no line passes yet, so the lines spread through the volume.
 */

export type VectorGrid = {
    x: ArrayLike<number>;
    y: ArrayLike<number>;
    z: ArrayLike<number>;
    /** The field at a node, numbered x outer, z inner. */
    at: (node: number) => [number, number, number];
    /** The field at every node at once, x, y and z of each, which spares a call per node;
     * filled in place. */
    fill?: (field: Float64Array) => void;
    /** Nodes cells must not touch, such as those in conductors. */
    skip?: (node: number) => boolean;
};

export type Streamline = {
    /** x, y, z of each point. */
    points: Float32Array;
    /** The field's strength at each point. */
    strengths: Float32Array;
};

export type StreamOptions = {
    /** How many lines at most. */
    count?: number;
    /** The step, as a share of the smallest node spacing. */
    step?: number;
    /** Where a line stops, as a share of the largest strength. */
    floor?: number;
    /** Steps per direction at most. */
    steps?: number;
};

export function streamlines(grid: VectorGrid, options: StreamOptions = {}): Streamline[] {
    const { count = 40, step: share = 1, floor = 0.02, steps = 2000 } = options;
    const axes = [grid.x, grid.y, grid.z];
    const [nx, ny, nz] = axes.map((a) => a.length);
    const total = nx * ny * nz;
    if (nx < 2 || ny < 2 || nz < 2) return [];

    const field = new Float64Array(3 * total);
    const strength = new Float64Array(total);
    const skipped = new Uint8Array(total);
    grid.fill?.(field);
    for (let node = 0; node < total; node++) {
        if (grid.skip?.(node)) {
            skipped[node] = 1;
            continue;
        }
        const at = 3 * node;
        if (!grid.fill) {
            const v = grid.at(node);
            field[at] = v[0];
            field[at + 1] = v[1];
            field[at + 2] = v[2];
        }
        for (let c = at; c < at + 3; c++) if (!Number.isFinite(field[c])) field[c] = 0;
        const [x, y, z] = [field[at], field[at + 1], field[at + 2]];
        strength[node] = Math.sqrt(x * x + y * y + z * z);
    }
    // The strong end of the field, not its peak: a feed's gap or a sheet's edge holds a
    // spike that would make the rest too weak to trace. From a sample, so it stays cheap.
    const every = Math.max(1, Math.floor(total / 20000));
    const sampled: number[] = [];
    for (let node = 0; node < total; node += every)
        if (!skipped[node] && strength[node] > 0) sampled.push(strength[node]);
    sampled.sort((a, b) => a - b);
    const top = sampled[Math.ceil(0.99 * (sampled.length - 1))] ?? 0;
    if (!(top > 0)) return [];

    // The step is a share of the cell a line is in, measured along the line, so it crosses
    // fine and coarse cells alike in about as many steps, and a flat cell, such as a board's
    // layer, does not shorten the steps of a line running along it.
    const size = new Float64Array(3);
    const node = (i: number, j: number, k: number) => (i * ny + j) * nz + k;

    /** The cell holding `value` along an axis, and where in it, or null outside. */
    const locate = (axis: ArrayLike<number>, value: number): [number, number] | null => {
        const last = axis.length - 1;
        if (!(value >= axis[0] && value <= axis[last])) return null;
        let low = 0;
        let high = last;
        while (high - low > 1) {
            const mid = (low + high) >> 1;
            if (axis[mid] <= value) low = mid;
            else high = mid;
        }
        return [low, (value - axis[low]) / (axis[high] - axis[low] || 1)];
    };

    // The cell a point is in along each axis, and where in it, found from the last one, as
    // a line's next point is nearly always in the same cell or the next.
    const cell = new Int32Array(3);
    const fraction = new Float64Array(3);
    const find = (a: number, value: number): boolean => {
        const axis = axes[a];
        const last = axis.length - 1;
        if (!(value >= axis[0] && value <= axis[last])) return false;
        let low = Math.min(cell[a], last - 1);
        if (value < axis[low] || value > axis[low + 1]) {
            if (low + 2 <= last && value >= axis[low + 1] && value <= axis[low + 2]) low++;
            else if (low > 0 && value >= axis[low - 1] && value <= axis[low]) low--;
            else {
                low = 0;
                let high = last;
                while (high - low > 1) {
                    const mid = (low + high) >> 1;
                    if (axis[mid] <= value) low = mid;
                    else high = mid;
                }
            }
        }
        cell[a] = low;
        fraction[a] = (value - axis[low]) / (axis[low + 1] - axis[low] || 1);
        return true;
    };

    const out = [0, 0, 0];
    /** The field at a point, into `out`; false outside or in a skipped cell. */
    const sample = (p: number[]): boolean => {
        if (!find(0, p[0]) || !find(1, p[1]) || !find(2, p[2])) return false;
        const [i, j, k] = [cell[0], cell[1], cell[2]];
        const [fx, fy, fz] = [fraction[0], fraction[1], fraction[2]];
        size[0] = grid.x[i + 1] - grid.x[i];
        size[1] = grid.y[j + 1] - grid.y[j];
        size[2] = grid.z[k + 1] - grid.z[k];
        let o0 = 0;
        let o1 = 0;
        let o2 = 0;
        const first = node(i, j, k);
        for (let corner = 0; corner < 8; corner++) {
            const a = corner & 1;
            const b = (corner >> 1) & 1;
            const d = corner >> 2;
            const id = first + (a * ny + b) * nz + d;
            if (skipped[id]) return false;
            const w = (a ? fx : 1 - fx) * (b ? fy : 1 - fy) * (d ? fz : 1 - fz);
            o0 += w * field[3 * id];
            o1 += w * field[3 * id + 1];
            o2 += w * field[3 * id + 2];
        }
        out[0] = o0;
        out[1] = o1;
        out[2] = o2;
        return true;
    };

    /** The field's unit direction at `p` times `sign`, into `out`; false where a line
     * stops. */
    const direction = (p: number[], sign: number): boolean => {
        if (!sample(p)) return false;
        const length = Math.hypot(out[0], out[1], out[2]);
        if (length < floor * top) return false;
        const scale = sign / length;
        out[0] *= scale;
        out[1] *= scale;
        out[2] *= scale;
        return true;
    };

    // Seeds spread over blocks, about as many as lines, one seed in each; and none where a
    // line already passes, on blocks of half that size.
    const voxels = (stride: number) => {
        const [cx, cy, cz] = [nx, ny, nz].map((n) => Math.ceil(n / stride));
        const at = (p: number[]) => {
            const index = [0, 1, 2].map((a) => {
                const cell = locate(axes[a], p[a]);
                return cell ? Math.floor((cell[0] + Math.round(cell[1])) / stride) : -1;
            });
            return index.some((i) => i < 0) ? -1 : (index[0] * cy + index[1]) * cz + index[2];
        };
        return { at, marks: new Uint8Array(cx * cy * cz) };
    };
    // Seed blocks are two passing blocks across, so each passing block lies in one of them.
    const fine = Math.max(1, Math.round(Math.cbrt(total / count) / 2));
    const seeded = voxels(2 * fine);
    const passed = voxels(fine);

    // Runge–Kutta's four slopes and the point each is taken at, reused by every step.
    const k = [new Float64Array(3), new Float64Array(3), new Float64Array(3), new Float64Array(3)];
    const q = [0, 0, 0];
    const span = Math.hypot(
        grid.x[nx - 1] - grid.x[0],
        grid.y[ny - 1] - grid.y[0],
        grid.z[nz - 1] - grid.z[0]
    );
    // A line stops once it has looked at what it shows: past a few lengths of the box, or
    // where it keeps to one spot, circling or turning back and forth, as at a node of the
    // field or along a conductor's edge.
    const LOOK = 16;
    const trace = (seed: number[], sign: number): number[][] => {
        const points: number[][] = [];
        const p = [...seed];
        let travelled = 0;
        let since = 0;
        for (let n = 0; n < steps; n++) {
            if (!direction(p, sign)) break;
            // Where the unit direction leaves a cell-sized box first.
            const across = Math.max(
                Math.abs(out[0]) / (size[0] || Infinity),
                Math.abs(out[1]) / (size[1] || Infinity),
                Math.abs(out[2]) / (size[2] || Infinity)
            );
            const h = share / (across || 1);
            k[0].set(out);
            let stopped = false;
            for (const [stage, part] of [
                [1, 0.5],
                [2, 0.5],
                [3, 1]
            ]) {
                const from = k[stage - 1];
                for (let c = 0; c < 3; c++) q[c] = p[c] + part * h * from[c];
                if (!direction(q, sign)) {
                    stopped = true;
                    break;
                }
                k[stage].set(out);
            }
            if (stopped) break;
            for (let c = 0; c < 3; c++)
                p[c] += (h / 6) * (k[0][c] + 2 * k[1][c] + 2 * k[2][c] + k[3][c]);
            points.push([p[0], p[1], p[2]]);
            travelled += h;
            since += h;
            if (travelled > 3 * span) break;
            // Back where it began: a closed line, as around a wire.
            if (
                travelled > 8 * h &&
                Math.hypot(p[0] - seed[0], p[1] - seed[1], p[2] - seed[2]) < 2 * h
            )
                break;
            if (n >= LOOK && n % LOOK === 0) {
                const back = points[n - LOOK];
                const moved = Math.hypot(p[0] - back[0], p[1] - back[1], p[2] - back[2]);
                if (moved < 0.2 * since) break;
                since = 0;
            }
        }
        return points;
    };

    // Strongest first, of the nodes strong enough to seed a line: only the strongest of each
    // block a passing line marks, as a line through it would rule out the rest of it, and
    // sorting most of a large volume's nodes would take longer than tracing the lines.
    const weakest = 4 * floor * top;
    const [bx, by, bz] = [nx, ny, nz].map((n) => Math.ceil(n / fine));
    const best = new Int32Array(bx * by * bz).fill(-1);
    for (let i = 0; i < nx; i++)
        for (let j = 0; j < ny; j++) {
            const row = (i * ny + j) * nz;
            const blocks = (Math.floor(i / fine) * by + Math.floor(j / fine)) * bz;
            for (let k = 0; k < nz; k++) {
                const at = row + k;
                if (skipped[at] || strength[at] < weakest) continue;
                const b = blocks + Math.floor(k / fine);
                if (best[b] < 0 || strength[at] > strength[best[b]]) best[b] = at;
            }
        }
    const order = best.filter((node) => node >= 0).sort((a, b) => strength[b] - strength[a]);

    const lines: Streamline[] = [];
    for (const seedNode of order) {
        if (lines.length >= count) break;
        const k = seedNode % nz;
        const j = Math.floor(seedNode / nz) % ny;
        const i = Math.floor(seedNode / (ny * nz));
        // Seeds sit inside cells, off the nodes, where interpolation is defined on all sides.
        const seed = [i, j, k].map((index, a) => {
            const axis = axes[a];
            const next = Math.min(index + 1, axis.length - 1);
            const prev = Math.max(index - 1, 0);
            return (
                axis[index] +
                0.25 * ((index + 1 < axis.length ? axis[next] : axis[prev]) - axis[index])
            );
        });
        const own = seeded.at(seed);
        const near = passed.at(seed);
        if (own < 0 || seeded.marks[own] || passed.marks[near]) continue;
        const back = trace(seed, -1).reverse();
        const forth = trace(seed, 1);
        const points = [...back, seed, ...forth];
        if (points.length < 3) continue;
        for (const p of points) {
            const v = passed.at(p);
            if (v >= 0) passed.marks[v] = 1;
        }
        seeded.marks[own] = 1;
        const strengths = points.map((p) => (sample(p) ? Math.hypot(out[0], out[1], out[2]) : 0));
        lines.push(simplified(points, strengths, top));
    }
    return lines;
}

/** Turns of less than this, radians, and changes of strength of less than this share of the
 * top, leave a point out: a straight, even stretch needs only its ends. */
const BEND = 0.02;
const SHADE = 0.01;

/** A traced line with the points it can do without left out: those where it neither turns
 * nor changes in strength enough to show, measured from the last point kept. */
function simplified(points: number[][], strengths: number[], top: number): Streamline {
    const kept = [0];
    for (let i = 1; i + 1 < points.length; i++) {
        const last = points[kept[kept.length - 1]];
        const [p, next] = [points[i], points[i + 1]];
        const a = [p[0] - last[0], p[1] - last[1], p[2] - last[2]];
        const b = [next[0] - p[0], next[1] - p[1], next[2] - p[2]];
        const la = Math.hypot(a[0], a[1], a[2]);
        const lb = Math.hypot(b[0], b[1], b[2]);
        const cos = la && lb ? (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb) : 1;
        const turn = Math.acos(Math.min(1, Math.max(-1, cos)));
        const shade = Math.abs(strengths[i] - strengths[kept[kept.length - 1]]) / top;
        if (turn > BEND || shade > SHADE) kept.push(i);
    }
    if (points.length > 1) kept.push(points.length - 1);
    const out = new Float32Array(3 * kept.length);
    kept.forEach((at, i) => out.set(points[at], 3 * i));
    return { points: out, strengths: Float32Array.from(kept, (at) => strengths[at]) };
}
