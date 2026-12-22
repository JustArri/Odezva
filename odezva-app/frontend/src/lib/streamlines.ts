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
    const { count = 40, step: share = 0.4, floor = 0.02, steps = 2000 } = options;
    const axes = [grid.x, grid.y, grid.z];
    const [nx, ny, nz] = axes.map((a) => a.length);
    const total = nx * ny * nz;
    if (nx < 2 || ny < 2 || nz < 2) return [];

    const field = new Float64Array(3 * total);
    const strength = new Float64Array(total);
    const skipped = new Uint8Array(total);
    for (let node = 0; node < total; node++) {
        if (grid.skip?.(node)) {
            skipped[node] = 1;
            continue;
        }
        const v = grid.at(node);
        for (let c = 0; c < 3; c++) field[3 * node + c] = Number.isFinite(v[c]) ? v[c] : 0;
        const [x, y, z] = [field[3 * node], field[3 * node + 1], field[3 * node + 2]];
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

    // The step is a share of the cell a line is in, so it crosses fine and coarse cells
    // alike in about as many steps.
    let local = 0;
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

    const out = [0, 0, 0];
    /** The field at a point, into `out`; false outside or in a skipped cell. */
    const sample = (p: number[]): boolean => {
        const cx = locate(grid.x, p[0]);
        const cy = locate(grid.y, p[1]);
        const cz = locate(grid.z, p[2]);
        if (!cx || !cy || !cz) return false;
        local = Math.min(
            grid.x[cx[0] + 1] - grid.x[cx[0]],
            grid.y[cy[0] + 1] - grid.y[cy[0]],
            grid.z[cz[0] + 1] - grid.z[cz[0]]
        );
        out[0] = out[1] = out[2] = 0;
        for (let corner = 0; corner < 8; corner++) {
            const [a, b, d] = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
            const id = node(cx[0] + a, cy[0] + b, cz[0] + d);
            if (skipped[id]) return false;
            const w = (a ? cx[1] : 1 - cx[1]) * (b ? cy[1] : 1 - cy[1]) * (d ? cz[1] : 1 - cz[1]);
            for (let c = 0; c < 3; c++) out[c] += w * field[3 * id + c];
        }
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
    const block = Math.max(1, Math.round(Math.cbrt(total / count)));
    const seeded = voxels(block);
    const passed = voxels(Math.max(1, Math.round(block / 2)));

    // Runge–Kutta's four slopes and the point each is taken at, reused by every step.
    const k = [new Float64Array(3), new Float64Array(3), new Float64Array(3), new Float64Array(3)];
    const q = [0, 0, 0];
    const trace = (seed: number[], sign: number): number[][] => {
        const points: number[][] = [];
        const p = [...seed];
        for (let n = 0; n < steps; n++) {
            if (!direction(p, sign)) break;
            const h = share * local;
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
            // Back where it began: a closed line, as around a wire.
            if (n > 8 && Math.hypot(p[0] - seed[0], p[1] - seed[1], p[2] - seed[2]) < h) break;
        }
        return points;
    };

    // Strongest first, of the nodes strong enough to seed a line.
    const candidates: number[] = [];
    for (let i = 0; i < total; i++)
        if (!skipped[i] && strength[i] >= 4 * floor * top) candidates.push(i);
    const order = Int32Array.from(candidates).sort((a, b) => strength[b] - strength[a]);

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
        lines.push({
            points: Float32Array.from(points.flat()),
            strengths: Float32Array.from(strengths)
        });
    }
    return lines;
}
