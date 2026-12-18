/**
 * Values on a surface of triangles, as surface current and charge monitors give them: one
 * value per triangle (cell), drawn flat or blended at the corners within a face.
 */

/** A surface's triangles: `vertices` 3 coordinates each, `cells` 3 vertex indices each,
 * `normals` 3 components per cell. */
export type SurfaceMesh = {
    vertices: ArrayLike<number>;
    cells: ArrayLike<number>;
    normals: ArrayLike<number>;
};

/** Cells whose normals are closer than this (cosine) blend at a shared corner: the
 * triangles of one face, or of a curved one, but not across a box's edge. */
const SAME_FACE = 0.8;

/**
 * For each corner of each cell (3 per cell, in order), the cells that blend into it: those
 * with a corner at the same place and a normal near its own. As offsets into a list:
 * corner k's cells are `cells[offsets[k]..offsets[k + 1]]`.
 */
export function cornerCells(mesh: SurfaceMesh): { offsets: Uint32Array; cells: Uint32Array } {
    const count = Math.floor(mesh.cells.length / 3);
    const { vertices, cells, normals } = mesh;
    // Corners at the same place, to a millionth of the surface's size.
    let size = 0;
    for (let i = 0; i < vertices.length; i++) size = Math.max(size, Math.abs(vertices[i]));
    const step = (size || 1) * 1e-6;
    const keyOf = (v: number) =>
        `${Math.round(vertices[3 * v] / step)},${Math.round(vertices[3 * v + 1] / step)},${Math.round(vertices[3 * v + 2] / step)}`;
    const atPlace = new Map<string, number[]>();
    const places: string[] = new Array(3 * count);
    for (let c = 0; c < count; c++) {
        for (let k = 0; k < 3; k++) {
            const key = keyOf(cells[3 * c + k]);
            places[3 * c + k] = key;
            const list = atPlace.get(key);
            if (list) list.push(c);
            else atPlace.set(key, [c]);
        }
    }
    const offsets = new Uint32Array(3 * count + 1);
    const out: number[] = [];
    for (let c = 0; c < count; c++) {
        for (let k = 0; k < 3; k++) {
            for (const other of atPlace.get(places[3 * c + k])!) {
                let dot = 0;
                for (let a = 0; a < 3; a++) dot += normals[3 * c + a] * normals[3 * other + a];
                if (dot > SAME_FACE) out.push(other);
            }
            offsets[3 * c + k + 1] = out.length;
        }
    }
    return { offsets, cells: Uint32Array.from(out) };
}

/** Each corner's value: the mean of its cells' finite values, NaN when none is. */
export function cornerValues(
    corners: { offsets: Uint32Array; cells: Uint32Array },
    values: ArrayLike<number>
): Float64Array {
    const out = new Float64Array(corners.offsets.length - 1);
    for (let k = 0; k < out.length; k++) {
        let sum = 0;
        let n = 0;
        for (let i = corners.offsets[k]; i < corners.offsets[k + 1]; i++) {
            const v = values[corners.cells[i]];
            if (Number.isFinite(v)) {
                sum += v;
                n++;
            }
        }
        out[k] = n ? sum / n : NaN;
    }
    return out;
}

/** Each cell's centroid, 3 coordinates per cell. */
export function centroids(mesh: SurfaceMesh): Float64Array {
    const count = Math.floor(mesh.cells.length / 3);
    const out = new Float64Array(3 * count);
    for (let c = 0; c < count; c++)
        for (let k = 0; k < 3; k++) {
            const v = mesh.cells[3 * c + k];
            for (let a = 0; a < 3; a++) out[3 * c + a] += mesh.vertices[3 * v + a] / 3;
        }
    return out;
}

/**
 * Cells for arrows about `spacing` apart: of the cells in each cube of that size, the one
 * nearest its center, one per face direction, so both sides of a thin sheet keep theirs.
 */
export function arrowCells(
    centers: ArrayLike<number>,
    normals: ArrayLike<number>,
    spacing: number
): number[] {
    const best = new Map<string, { cell: number; distance: number }>();
    const count = Math.floor(centers.length / 3);
    for (let c = 0; c < count; c++) {
        const bin = [0, 1, 2].map((a) => Math.floor(centers[3 * c + a] / spacing));
        // The normal's main direction and sign.
        let main = 0;
        for (let a = 1; a < 3; a++)
            if (Math.abs(normals[3 * c + a]) > Math.abs(normals[3 * c + main])) main = a;
        const side = `${main}${normals[3 * c + main] > 0 ? '+' : '-'}`;
        const key = `${bin.join()},${side}`;
        let distance = 0;
        for (let a = 0; a < 3; a++)
            distance += (centers[3 * c + a] - (bin[a] + 0.5) * spacing) ** 2;
        const held = best.get(key);
        if (!held || distance < held.distance) best.set(key, { cell: c, distance });
    }
    return [...best.values()].map(({ cell }) => cell).sort((a, b) => a - b);
}
