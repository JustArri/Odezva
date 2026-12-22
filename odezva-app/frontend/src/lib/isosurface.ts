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

/** The triangles where the value is `level`, as x, y, z of each corner, three per triangle. */
export function isosurface(grid: NodeGrid, level: number): Float32Array {
    const [nx, ny, nz] = [grid.x.length, grid.y.length, grid.z.length];
    const values = grid.values;
    // Each corner's node from the cell's first, and its offsets along x, y and z.
    const offsets = corners.map(([a, b, d]) => (a * ny + b) * nz + d);
    const out = new Growing();
    const p = new Float64Array(24);
    const v = new Float64Array(8);
    const skip = grid.skip;
    for (let i = 0; i + 1 < nx; i++) {
        for (let j = 0; j + 1 < ny; j++) {
            const row = (i * ny + j) * nz;
            cells: for (let k = 0; k + 1 < nz; k++) {
                const first = row + k;
                let below = 0;
                for (let c = 0; c < 8; c++) {
                    const value = values[first + offsets[c]];
                    if (!(value === value) || !Number.isFinite(value)) continue cells;
                    v[c] = value;
                    if (value < level) below++;
                }
                // Most cells lie wholly on one side: nothing more to read.
                if (below === 0 || below === 8) continue;
                if (skip) for (let c = 0; c < 8; c++) if (skip(first + offsets[c])) continue cells;
                for (let c = 0; c < 8; c++) {
                    const [a, b, d] = corners[c];
                    p[3 * c] = grid.x[i + a];
                    p[3 * c + 1] = grid.y[j + b];
                    p[3 * c + 2] = grid.z[k + d];
                }
                for (const tet of tetrahedra) march(tet, p, v, level, out);
            }
        }
    }
    return out.array();
}

/** Floats appended as they come, without boxing them in an array. */
class Growing {
    private data = new Float32Array(1 << 16);
    private length = 0;
    push(x: number, y: number, z: number) {
        if (this.length + 3 > this.data.length) {
            const larger = new Float32Array(this.data.length * 2);
            larger.set(this.data);
            this.data = larger;
        }
        this.data[this.length++] = x;
        this.data[this.length++] = y;
        this.data[this.length++] = z;
    }
    array(): Float32Array {
        return this.data.slice(0, this.length);
    }
}

// A point where the level crosses an edge, written into `into` at `at`.
const crossings = new Float64Array(12);

function cross(p: Float64Array, v: Float64Array, level: number, a: number, b: number, at: number) {
    const t = (level - v[a]) / (v[b] - v[a]);
    for (let e = 0; e < 3; e++)
        crossings[at + e] = p[3 * a + e] + t * (p[3 * b + e] - p[3 * a + e]);
}

function march(tet: number[], p: Float64Array, v: Float64Array, level: number, out: Growing) {
    let insideCount = 0;
    const inside = [0, 0, 0, 0];
    const outside = [0, 0, 0, 0];
    let outsideCount = 0;
    for (const c of tet) {
        if (v[c] < level) inside[insideCount++] = c;
        else outside[outsideCount++] = c;
    }
    if (!insideCount || !outsideCount) return;
    // Up the gradient: from a node below the level to one above it.
    const [o, n] = [3 * outside[0], 3 * inside[0]];
    const up0 = p[o] - p[n];
    const up1 = p[o + 1] - p[n + 1];
    const up2 = p[o + 2] - p[n + 2];
    const emit = (a: number, b: number, c: number) => {
        const u0 = crossings[b] - crossings[a];
        const u1 = crossings[b + 1] - crossings[a + 1];
        const u2 = crossings[b + 2] - crossings[a + 2];
        const w0 = crossings[c] - crossings[a];
        const w1 = crossings[c + 1] - crossings[a + 1];
        const w2 = crossings[c + 2] - crossings[a + 2];
        const facing =
            (u1 * w2 - u2 * w1) * up0 + (u2 * w0 - u0 * w2) * up1 + (u0 * w1 - u1 * w0) * up2;
        const [second, third] = facing < 0 ? [c, b] : [b, c];
        out.push(crossings[a], crossings[a + 1], crossings[a + 2]);
        out.push(crossings[second], crossings[second + 1], crossings[second + 2]);
        out.push(crossings[third], crossings[third + 1], crossings[third + 2]);
    };
    if (insideCount === 1 || outsideCount === 1) {
        const lone = insideCount === 1 ? inside[0] : outside[0];
        const others = insideCount === 1 ? outside : inside;
        cross(p, v, level, lone, others[0], 0);
        cross(p, v, level, lone, others[1], 3);
        cross(p, v, level, lone, others[2], 6);
        emit(0, 3, 6);
    } else {
        const [a, b] = inside;
        const [c, d] = outside;
        cross(p, v, level, a, c, 0);
        cross(p, v, level, a, d, 3);
        cross(p, v, level, b, c, 6);
        cross(p, v, level, b, d, 9);
        emit(0, 3, 9);
        emit(0, 9, 6);
    }
}
