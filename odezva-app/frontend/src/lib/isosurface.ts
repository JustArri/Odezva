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
    const node = (i: number, j: number, k: number) => (i * ny + j) * nz + k;
    const out: number[] = [];
    const p: number[][] = Array.from({ length: 8 }, () => [0, 0, 0]);
    const v = new Float64Array(8);
    const ids = new Int32Array(8);

    for (let i = 0; i + 1 < nx; i++) {
        for (let j = 0; j + 1 < ny; j++) {
            cells: for (let k = 0; k + 1 < nz; k++) {
                let below = 0;
                for (let c = 0; c < 8; c++) {
                    const [a, b, d] = corners[c];
                    const id = node(i + a, j + b, k + d);
                    const value = grid.values[id];
                    if (!Number.isFinite(value) || grid.skip?.(id)) continue cells;
                    ids[c] = id;
                    v[c] = value;
                    p[c][0] = grid.x[i + a];
                    p[c][1] = grid.y[j + b];
                    p[c][2] = grid.z[k + d];
                    if (value < level) below++;
                }
                if (below === 0 || below === 8) continue;
                for (const tet of tetrahedra) march(tet, p, v, level, out);
            }
        }
    }
    return Float32Array.from(out);
}

function march(tet: number[], p: number[][], v: Float64Array, level: number, out: number[]) {
    const inside = tet.filter((c) => v[c] < level);
    const outside = tet.filter((c) => v[c] >= level);
    if (!inside.length || !outside.length) return;
    const cross = (a: number, b: number) => {
        const t = (level - v[a]) / (v[b] - v[a]);
        return [0, 1, 2].map((e) => p[a][e] + t * (p[b][e] - p[a][e]));
    };
    // Up the gradient: from a node below the level to one above it.
    const up = [0, 1, 2].map((e) => p[outside[0]][e] - p[inside[0]][e]);
    const emit = (a: number[], b: number[], c: number[]) => {
        const u = [0, 1, 2].map((e) => b[e] - a[e]);
        const w = [0, 1, 2].map((e) => c[e] - a[e]);
        const n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        const facing = n[0] * up[0] + n[1] * up[1] + n[2] * up[2];
        out.push(...a, ...(facing < 0 ? c : b), ...(facing < 0 ? b : c));
    };
    if (inside.length === 1 || outside.length === 1) {
        const [lone, others] = inside.length === 1 ? [inside[0], outside] : [outside[0], inside];
        emit(cross(lone, others[0]), cross(lone, others[1]), cross(lone, others[2]));
    } else {
        const [a, b] = inside;
        const [c, d] = outside;
        const ac = cross(a, c);
        const ad = cross(a, d);
        const bc = cross(b, c);
        const bd = cross(b, d);
        emit(ac, ad, bd);
        emit(ac, bd, bc);
    }
}
