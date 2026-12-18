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

/**
 * A 2D surface, segments of outlines in the x–z plane (`cells` 2 vertex indices each),
 * drawn as thin prisms: `depth` along y and `width` out along each segment's normal, so
 * that they show both from along y and from the side. Eight triangles per segment, all
 * with the segment's normal; `cellOf` names each triangle's segment.
 */
export function extrudeSegments(
    mesh: SurfaceMesh,
    depth: number,
    width: number
): SurfaceMesh & { cellOf: Uint32Array } {
    const count = Math.floor(mesh.cells.length / 2);
    const vertices = new Float64Array(24 * count);
    const cells = new Uint32Array(24 * count);
    const normals = new Float64Array(24 * count);
    const cellOf = new Uint32Array(8 * count);
    // Corners: a and b on the outline, then out along the normal; in front, then behind.
    const quads = [
        [0, 1, 3, 2], // in front, y = −depth/2
        [4, 6, 7, 5], // behind
        [2, 3, 7, 6], // the outer side
        [0, 4, 5, 1] // on the outline
    ];
    for (let s = 0; s < count; s++) {
        const ends = [mesh.cells[2 * s], mesh.cells[2 * s + 1]];
        const [nx, nz] = [mesh.normals[3 * s], mesh.normals[3 * s + 2]];
        for (let k = 0; k < 8; k++) {
            const v = ends[k & 1];
            const out = k & 2 ? width : 0;
            const at = 24 * s + 3 * k;
            vertices[at] = mesh.vertices[3 * v] + out * nx;
            vertices[at + 1] = ((k & 4 ? 1 : -1) * depth) / 2;
            vertices[at + 2] = mesh.vertices[3 * v + 2] + out * nz;
        }
        quads.forEach(([a, b, c, d], q) => {
            cells.set(
                [a, b, c, a, c, d].map((k) => 8 * s + k),
                24 * s + 6 * q
            );
        });
        for (let t = 8 * s; t < 8 * s + 8; t++) {
            cellOf[t] = s;
            for (let i = 0; i < 3; i++) normals[3 * t + i] = mesh.normals[3 * s + i];
        }
    }
    return { vertices, cells, normals, cellOf };
}

/** Per-segment values spread to the triangles `cellOf` maps them to. */
export function perTriangle(values: ArrayLike<number>, cellOf: Uint32Array): Float64Array {
    const out = new Float64Array(cellOf.length);
    for (let t = 0; t < cellOf.length; t++) out[t] = values[cellOf[t]];
    return out;
}
