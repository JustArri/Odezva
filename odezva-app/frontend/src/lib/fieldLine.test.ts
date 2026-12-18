import { expect, test } from 'bun:test';
import { sampleAlong } from './fieldLine';

const axis = (n: number) => Float64Array.from({ length: n }, (_, i) => i);

test('a linear field is exact along a line', () => {
    const n = 5;
    const [x, z] = [axis(n), axis(n)];
    // 2x + 3z, nodes x outer.
    const values = Float64Array.from(
        { length: n * n },
        (_, node) => 2 * Math.floor(node / n) + 3 * (node % n)
    );
    const { distance, value } = sampleAlong(values, x, z, [0.5, 0.5], [3.5, 2.5], 11);
    expect(distance.at(-1)).toBeCloseTo(Math.hypot(3, 2), 9);
    for (let s = 0; s < 11; s++) {
        const t = s / 10;
        expect(value[s]).toBeCloseTo(2 * (0.5 + 3 * t) + 3 * (0.5 + 2 * t), 9);
    }
});

test('outside the grid and at skipped nodes there is no value', () => {
    const [x, z] = [axis(3), axis(3)];
    const values = new Float64Array(9).fill(1);
    const { value } = sampleAlong(values, x, z, [-1, 1], [1.5, 1], 6, (node) => node === 7);
    expect(Number.isNaN(value[0])).toBe(true);
    expect(value[2]).toBeCloseTo(1, 9);
    // Past x = 1 the cell touches node 7, (2, 1).
    expect(Number.isNaN(value[5])).toBe(true);
});
