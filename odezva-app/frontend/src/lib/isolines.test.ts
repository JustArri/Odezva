import { expect, test } from 'bun:test';
import { isolineLevels, isolines } from './isolines';

const axis = (n: number) => Float64Array.from({ length: n }, (_, i) => -1 + (2 * i) / (n - 1));

test('levels sit evenly inside the range', () => {
    expect(isolineLevels([-1, 1], 3)).toEqual([-0.5, 0, 0.5]);
    expect(isolineLevels([0, 0], 3)).toEqual([]);
});

test('a radial field gives circles at the level', () => {
    const n = 41;
    const [x, z] = [axis(n), axis(n)];
    const values = Float64Array.from({ length: n * n }, (_, node) =>
        Math.hypot(x[Math.floor(node / n)], z[node % n])
    );
    const segments = isolines(values, x, z, [0.5]);
    expect(segments.length > 40).toBe(true);
    for (let s = 0; s < segments.length; s += 2) {
        expect(Math.abs(Math.hypot(segments[s], segments[s + 1]) - 0.5) < 0.01).toBe(true);
    }
});

test('a linear field gives a straight line, and skipped cells none', () => {
    const n = 5;
    const [x, z] = [axis(n), axis(n)];
    const values = Float64Array.from({ length: n * n }, (_, node) => x[Math.floor(node / n)]);
    const segments = isolines(values, x, z, [0.25]);
    expect(segments.length).toBe(4 * (n - 1));
    for (let s = 0; s < segments.length; s += 2) expect(segments[s]).toBeCloseTo(0.25, 9);
    expect(isolines(values, x, z, [0.25], () => true).length).toBe(0);
});

test('a saddle joins as the cell mean says', () => {
    const [x, z] = [Float64Array.of(0, 1), Float64Array.of(0, 1)];
    // Corners (0,0)=1, (1,0)=0, (1,1)=1, (0,1)=0, nodes x outer: the mean, 0.5, sits above 0.4.
    const values = Float64Array.of(1, 0, 0, 1);
    const segments = isolines(values, x, z, [0.4]);
    expect(segments.length).toBe(8);
    // Each segment cuts off a low corner: (1,0) or (0,1), so neither passes near (0,0).
    for (let s = 0; s < 8; s += 4) {
        const mid = [(segments[s] + segments[s + 2]) / 2, (segments[s + 1] + segments[s + 3]) / 2];
        expect(Math.hypot(mid[0] - 1, mid[1]) < 0.5 || Math.hypot(mid[0], mid[1] - 1) < 0.5).toBe(
            true
        );
    }
});
