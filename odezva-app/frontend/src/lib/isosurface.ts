/**
 * Isosurfaces of a scalar on a rectilinear node grid, by marching tetrahedra: each cell splits
 * into six tetrahedra along its main diagonal, and the surface crosses each tetrahedron's
 * edges where the value, linear between their nodes, reaches the level. Exact for a linear
 * field, it needs no case tables, and it keeps every triangle facing up the gradient.
 */

/** Node values in x-outer, z-inner order, with the axes' coordinates. */
export type NodeGrid = {
    x: ArrayLike<number>;
    y: ArrayLike<number>;
    z: ArrayLike<number>;
    values: ArrayLike<number>;
    /** Nodes cells must not touch, such as those in conductors, where the surface stays open. */
    skip?: (node: number) => boolean;
};

// The cell's corners as x, y and z offsets, numbered x + 2y + 4z.
const corners = [0, 1, 2, 3, 4, 5, 6, 7].map((c) => [c & 1, (c >> 1) & 1, (c >> 2) & 1]);
// Six tetrahedra sharing the diagonal from corner 0 to corner 7.
const tetrahedra = [
    [0, 1, 3, 7],
    [0, 1, 5, 7],
    [0, 2, 3, 7],
    [0, 2, 6, 7],
    [0, 4, 5, 7],
    [0, 4, 6, 7]
];

/** A surface whose triangles share their corners: three indices into `positions` each. */
export type Surface = { positions: Float32Array; index: Uint32Array };

/** The triangles where the value is `level`, as x, y, z of each corner, three per triangle. */
export function isosurface(grid: NodeGrid, level: number): Float32Array {
    const { positions, index } = isosurfaceMesh(grid, level);
    const out = new Float32Array(3 * index.length);
    for (let i = 0; i < index.length; i++)
        out.set(positions.subarray(3 * index[i], 3 * index[i] + 3), 3 * i);
    return out;
}

/** The surface where the value is `level`, its corners shared: each lies on an edge between
 * two nodes, so triangles meeting there take the one point and the surface shades smoothly. */
export function isosurfaceMesh(grid: NodeGrid, level: number): Surface {
    const [nx, ny, nz] = [grid.x.length, grid.y.length, grid.z.length];
    const values = grid.values;
    // Each corner's node from the cell's first, and its offsets along x, y and z.
    const offsets = corners.map(([a, b, d]) => (a * ny + b) * nz + d);
    const march = new Marcher(ny, nz, values, level);
    const v = new Float64Array(8);
    const skip = grid.skip;
    for (let i = 0; i + 1 < nx; i++) {
        march.layer(i);
        for (let j = 0; j + 1 < ny; j++) {
            const row = (i * ny + j) * nz;
            cells: for (let k = 0; k + 1 < nz; k++) {
                const first = row + k;
                let below = 0;
                for (let c = 0; c < 8; c++) {
                    const value = values[first + offsets[c]];
                    if (!Number.isFinite(value)) continue cells;
                    v[c] = value;
                    if (value < level) below++;
                }
                // Most cells lie wholly on one side: nothing more to read.
                if (below === 0 || below === 8) continue;
                if (skip) for (let c = 0; c < 8; c++) if (skip(first + offsets[c])) continue cells;
                for (let c = 0; c < 8; c++) {
                    const at = 3 * c;
                    march.p[at] = grid.x[i + (c & 1)];
                    march.p[at + 1] = grid.y[j + ((c >> 1) & 1)];
                    march.p[at + 2] = grid.z[k + (c >> 2)];
                    march.nodes[c] = first + offsets[c];
                }
                march.cell(j, k);
                for (let t = 0; t < 6; t++) march.tetrahedron(tetrahedra[t], v);
            }
        }
    }
    return march.surface();
}

/** Each vertex's normal: the mean of its triangles' normals, weighted by their areas. */
export function vertexNormals({ positions, index }: Surface): Float32Array {
    const normals = new Float32Array(positions.length);
    for (let t = 0; t < index.length; t += 3) {
        const a = 3 * index[t];
        const b = 3 * index[t + 1];
        const c = 3 * index[t + 2];
        const u0 = positions[b] - positions[a];
        const u1 = positions[b + 1] - positions[a + 1];
        const u2 = positions[b + 2] - positions[a + 2];
        const w0 = positions[c] - positions[a];
        const w1 = positions[c + 1] - positions[a + 1];
        const w2 = positions[c + 2] - positions[a + 2];
        const n0 = u1 * w2 - u2 * w1;
        const n1 = u2 * w0 - u0 * w2;
        const n2 = u0 * w1 - u1 * w0;
        normals[a] += n0;
        normals[a + 1] += n1;
        normals[a + 2] += n2;
        normals[b] += n0;
        normals[b + 1] += n1;
        normals[b + 2] += n2;
        normals[c] += n0;
        normals[c + 1] += n1;
        normals[c + 2] += n2;
    }
    for (let at = 0; at < normals.length; at += 3) {
        const length = Math.hypot(normals[at], normals[at + 1], normals[at + 2]) || 1;
        normals[at] /= length;
        normals[at + 1] /= length;
        normals[at + 2] /= length;
    }
    return normals;
}

/** Numbers appended as they come, without boxing them in an array. */
class Growing<T extends Float32Array | Uint32Array> {
    private length = 0;
    constructor(public data: T) {}
    push(x: number) {
        if (this.length === this.data.length) {
            const larger = new (this.data.constructor as new (n: number) => T)(2 * this.length);
            larger.set(this.data);
            this.data = larger;
        }
        this.data[this.length++] = x;
    }
    get size() {
        return this.length;
    }
    array(): T {
        return this.data.slice(0, this.length) as T;
    }
}

/** Marches a cell's tetrahedra, its corners' points in `p` and nodes in `nodes`. */
class Marcher {
    readonly p = new Float64Array(24);
    readonly nodes = new Float64Array(8);
    private positions = new Growing(new Float32Array(1 << 16));
    private index = new Growing(new Uint32Array(1 << 16));
    /**
     * The vertex on each edge crossed so far, by the edge's lower node and its direction, one
     * of the seven toward the corners above it; −1 for none yet. A cell's edges start at its
     * own x layer or the next, so two layers are kept, rolled as the cells move along x.
     */
    private here: Int32Array;
    private next: Int32Array;
    private j = 0;
    private k = 0;
    private corner = new Int32Array(4);

    constructor(
        private ny: number,
        private nz: number,
        private values: ArrayLike<number>,
        private level: number
    ) {
        this.here = new Int32Array(7 * ny * nz).fill(-1);
        this.next = new Int32Array(7 * ny * nz).fill(-1);
    }

    /** Moves to the cells from x layer `i`: the next layer's edges become this one's. */
    layer(i: number) {
        if (i === 0) return;
        [this.here, this.next] = [this.next, this.here];
        this.next.fill(-1);
    }

    /** The cell at `j` and `k` of the layer, whose corners `p` and `nodes` hold. */
    cell(j: number, k: number) {
        this.j = j;
        this.k = k;
    }

    surface(): Surface {
        return { positions: this.positions.array(), index: this.index.array() };
    }

    /** The vertex where the level crosses the edge from corner `a` to `b`, from the lower
     * node, so both cells sharing the edge place it alike. */
    private cross(a: number, b: number): number {
        // Every tetrahedron's edge runs from a corner to one with more offsets set.
        if (a > b) [a, b] = [b, a];
        const layer = a & 1 ? this.next : this.here;
        const key = 7 * ((this.j + ((a >> 1) & 1)) * this.nz + this.k + (a >> 2)) + ((a ^ b) - 1);
        const known = layer[key];
        if (known >= 0) return known;
        const [va, vb] = [this.values[this.nodes[a]], this.values[this.nodes[b]]];
        const t = (this.level - va) / (vb - va);
        const p = this.p;
        for (let e = 0; e < 3; e++)
            this.positions.push(p[3 * a + e] + t * (p[3 * b + e] - p[3 * a + e]));
        const vertex = this.positions.size / 3 - 1;
        layer[key] = vertex;
        return vertex;
    }

    /** A triangle facing along `up`. */
    private emit(a: number, b: number, c: number, up: number[]) {
        const q = this.positions.data;
        const [pa, pb, pc] = [3 * a, 3 * b, 3 * c];
        const u0 = q[pb] - q[pa];
        const u1 = q[pb + 1] - q[pa + 1];
        const u2 = q[pb + 2] - q[pa + 2];
        const w0 = q[pc] - q[pa];
        const w1 = q[pc + 1] - q[pa + 1];
        const w2 = q[pc + 2] - q[pa + 2];
        const facing =
            (u1 * w2 - u2 * w1) * up[0] + (u2 * w0 - u0 * w2) * up[1] + (u0 * w1 - u1 * w0) * up[2];
        this.index.push(a);
        this.index.push(facing < 0 ? c : b);
        this.index.push(facing < 0 ? b : c);
    }

    private up = [0, 0, 0];

    tetrahedron(tet: number[], v: Float64Array) {
        const corner = this.corner;
        let inside = 0;
        let outside = 3;
        for (const c of tet) {
            if (v[c] < this.level) corner[inside++] = c;
            else corner[outside--] = c;
        }
        if (inside === 0 || inside === 4) return;
        // Up the gradient: from a node below the level to one above it.
        const [o, n] = [3 * corner[3], 3 * corner[0]];
        const p = this.p;
        const up = this.up;
        for (let e = 0; e < 3; e++) up[e] = p[o + e] - p[n + e];
        if (inside === 1 || inside === 3) {
            // One corner on its own side, at 0 when it is below, at 3 when above.
            const lone = inside === 1 ? 0 : 3;
            const others = inside === 1 ? [1, 2, 3] : [0, 1, 2];
            this.emit(
                this.cross(corner[lone], corner[others[0]]),
                this.cross(corner[lone], corner[others[1]]),
                this.cross(corner[lone], corner[others[2]]),
                up
            );
        } else {
            const [a, b, c, d] = [corner[0], corner[1], corner[3], corner[2]];
            const ac = this.cross(a, c);
            const ad = this.cross(a, d);
            const bc = this.cross(b, c);
            const bd = this.cross(b, d);
            this.emit(ac, ad, bd, up);
            this.emit(ac, bd, bc, up);
        }
    }
}
