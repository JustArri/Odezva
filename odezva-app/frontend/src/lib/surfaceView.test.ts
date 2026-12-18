import { expect, test } from 'bun:test';
import { arrowCells, centroids, cornerCells, cornerValues, type SurfaceMesh } from './surfaceView';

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
