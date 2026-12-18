import { expect, test } from 'bun:test';
import { streamlines } from './streamlines';

const axis = (n: number, from = -1, to = 1) =>
    Float64Array.from({ length: n }, (_, i) => from + ((to - from) * i) / (n - 1));

function grid(f: (x: number, y: number, z: number) => [number, number, number], n = 11) {
    const [x, y, z] = [axis(n), axis(n), axis(n)];
    const at = (node: number) => {
        const k = node % n;
        const j = Math.floor(node / n) % n;
        const i = Math.floor(node / (n * n));
        return f(x[i], y[j], z[k]);
    };
    return { x, y, z, at };
}

test('a uniform field gives straight lines across the volume', () => {
    const lines = streamlines(
        grid(() => [1, 0, 0]),
        { count: 5 }
    );
    expect(lines.length > 0).toBe(true);
    for (const { points } of lines) {
        const first = points.slice(0, 3);
        const last = points.slice(points.length - 3);
        expect(last[1]).toBeCloseTo(first[1], 6);
        expect(last[2]).toBeCloseTo(first[2], 6);
        expect(last[0] - first[0] > 1.8).toBe(true);
    }
});

test('a circulating field gives closed circles', () => {
    const lines = streamlines(
        grid((x, y) => [-y, x, 0]),
        { count: 3 }
    );
    expect(lines.length > 0).toBe(true);
    for (const { points } of lines) {
        const r0 = Math.hypot(points[0], points[1]);
        for (let i = 0; i < points.length; i += 3) {
            expect(Math.abs(Math.hypot(points[i], points[i + 1]) - r0) < 0.02 * r0 + 1e-3).toBe(
                true
            );
        }
    }
});

test('lines stop at skipped nodes', () => {
    const g = grid(() => [1, 0, 0]);
    // Skip every node with x > 0: lines end before it.
    const n = 11;
    const lines = streamlines(
        { ...g, skip: (node) => g.x[Math.floor(node / (n * n))] > 0.001 },
        { count: 4 }
    );
    for (const { points } of lines) {
        for (let i = 0; i < points.length; i += 3) expect(points[i] <= 0.001).toBe(true);
    }
});
