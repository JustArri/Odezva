import { expect, test } from 'bun:test';
import {
    arrowCells,
    centroids,
    cornerCells,
    cornerValues,
    extrudeSegments,
    perTriangle,
    type SurfaceMesh
} from './surfaceView';

/** Two triangles of a square in z = 0, and one standing on its edge x = 1, as a solver gives
 * them: each with its own vertices. */
function fold(): SurfaceMesh {
    const vertices = [
        // In z = 0.
        0, 0, 0, 1, 0, 0, 1, 1, 0,
        // In z = 0.
        0, 0, 0, 1, 1, 0, 0, 1, 0,
        // In x = 1, up from the square's edge.
        1, 0, 0, 1, 1, 0, 1, 0, 1
    ];
    return {
        vertices,
        cells: [0, 1, 2, 3, 4, 5, 6, 7, 8],
        normals: [0, 0, 1, 0, 0, 1, 1, 0, 0]
    };
}

test('corners blend within a face, not across an edge', () => {
    const corners = cornerCells(fold());
    // The first cell's corner (1, 1, 0) is shared with the second, and with the
    // standing one, whose normal turns away.
    const values = cornerValues(corners, [1, 3, 100]);
    expect(values[2]).toBe(2);
    // Its corner (1, 0, 0) is its own in the square.
    expect(values[1]).toBe(1);
    // The standing cell keeps its own value at its corners.
    expect(values[6]).toBe(100);
    expect(values[7]).toBe(100);
});

test('a corner without a finite value is NaN', () => {
    const values = cornerValues(cornerCells(fold()), [NaN, NaN, 5]);
    expect(Number.isNaN(values[0])).toBe(true);
    expect(values[8]).toBe(5);
});

test('arrows take one cell per cube and per side', () => {
    const mesh = fold();
    const centers = centroids(mesh);
    expect(centers[0]).toBeCloseTo(2 / 3);
    // One cube holds all three: the square's two share a side, the standing one has its own.
    expect(arrowCells(centers, mesh.normals, 10)).toEqual([0, 2]);
    // Smaller cubes keep each.
    expect(arrowCells(centers, mesh.normals, 0.5)).toEqual([0, 1, 2]);
});

test('2D segments become thin prisms, eight triangles each', () => {
    // One segment from (0, 0) to (1, 0) in x–z, its normal along −z.
    const prism = extrudeSegments(
        { vertices: [0, 0, 0, 1, 0, 0], cells: [0, 1], normals: [0, 0, -1] },
        0.2,
        0.05
    );
    expect(Array.from(prism.cellOf)).toEqual([0, 0, 0, 0, 0, 0, 0, 0]);
    expect(prism.normals[23]).toBe(-1);
    const ys = new Set([0, 1, 2, 3, 4, 5, 6, 7].map((k) => prism.vertices[3 * k + 1]));
    expect([...ys].sort()).toEqual([-0.1, 0.1]);
    // Out along the normal: z down to −0.05.
    const zs = [0, 1, 2, 3, 4, 5, 6, 7].map((k) => prism.vertices[3 * k + 2]);
    expect(Math.min(...zs)).toBeCloseTo(-0.05);
    const area = (t: number) => {
        const p = [0, 1, 2].map((k) => prism.cells[3 * t + k]);
        const v = (i: number, a: number) => prism.vertices[3 * p[i] + a];
        const u = [0, 1, 2].map((a) => v(1, a) - v(0, a));
        const w = [0, 1, 2].map((a) => v(2, a) - v(0, a));
        const c = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        return Math.hypot(...c) / 2;
    };
    // Two faces 1 by 0.05 along y, two 1 by 0.2 across it.
    const total = [0, 1, 2, 3, 4, 5, 6, 7].reduce((sum, t) => sum + area(t), 0);
    expect(total).toBeCloseTo(2 * 0.05 + 2 * 0.2);
    expect(Array.from(perTriangle([7], prism.cellOf.subarray(0, 2)))).toEqual([7, 7]);
});
