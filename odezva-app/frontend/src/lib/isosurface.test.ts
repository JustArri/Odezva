import { expect, test } from 'bun:test';
import { isosurface, isosurfaceMesh, vertexNormals } from './isosurface';

const axis = (n: number) => Float64Array.from({ length: n }, (_, i) => i / (n - 1));

function grid(f: (x: number, y: number, z: number) => number, n = 6) {
    const [x, y, z] = [axis(n), axis(n), axis(n)];
    const values = new Float64Array(n * n * n);
    for (let i = 0; i < n; i++)
        for (let j = 0; j < n; j++)
            for (let k = 0; k < n; k++) values[(i * n + j) * n + k] = f(x[i], y[j], z[k]);
    return { x, y, z, values };
}

test('a linear field gives a flat surface exactly at the level', () => {
    const points = isosurface(
        grid((x, y, z) => x + 2 * y - z),
        0.7
    );
    expect(points.length > 0).toBe(true);
    for (let i = 0; i < points.length; i += 3) {
        expect(points[i] + 2 * points[i + 1] - points[i + 2]).toBeCloseTo(0.7, 5);
    }
});

test('triangles face up the gradient', () => {
    const points = isosurface(
        grid((x) => x),
        0.5
    );
    for (let i = 0; i < points.length; i += 9) {
        const u = [0, 1, 2].map((e) => points[i + 3 + e] - points[i + e]);
        const w = [0, 1, 2].map((e) => points[i + 6 + e] - points[i + e]);
        // The x part of u × w: positive, along the gradient.
        expect(u[1] * w[2] - u[2] * w[1] > 0).toBe(true);
    }
});

test('no surface where the level is out of range, and none in skipped cells', () => {
    expect(
        isosurface(
            grid((x) => x),
            2
        ).length
    ).toBe(0);
    const g = grid((x) => x);
    expect(isosurface({ ...g, skip: () => true }, 0.5).length).toBe(0);
});

test('triangles share their corners, whose normals point up the gradient', () => {
    const surface = isosurfaceMesh(
        grid((x, y, z) => x + 2 * y - z),
        0.7
    );
    const triangles = surface.index.length / 3;
    expect(triangles > 0).toBe(true);
    // A flat sheet of triangles has about half as many corners as triangles.
    expect(surface.positions.length / 3 < triangles).toBe(true);
    const normals = vertexNormals(surface);
    const gradient = [1, 2, -1].map((g) => g / Math.sqrt(6));
    for (let at = 0; at < normals.length; at += 3)
        expect(
            normals[at] * gradient[0] +
                normals[at + 1] * gradient[1] +
                normals[at + 2] * gradient[2]
        ).toBeCloseTo(1, 4);
});
