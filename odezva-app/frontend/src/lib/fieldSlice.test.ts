import { expect, test } from 'bun:test';
import {
    defaultNormal,
    insideSolid,
    invert3,
    lineAxis,
    rasterLoops,
    sliceArray,
    sliceArrays
} from './fieldSlice';
import { apply3, type Affine3 } from './solids';

// Values 100 x + 10 y + z over a 2 × 3 × 4 volume, x outer.
const shape: [number, number, number] = [2, 3, 4];
const volume = {
    shape: [...shape],
    complex: false,
    data: Float64Array.from({ length: 24 }, (_, k) => {
        const [x, y, z] = [Math.floor(k / 12), Math.floor(k / 4) % 3, k % 4];
        return 100 * x + 10 * y + z;
    })
};
const axis = (n: number) => ({
    shape: [n],
    complex: false,
    data: Float64Array.from({ length: n }, (_, i) => i)
});

test('a plane keeps its axes in order, across outer', () => {
    expect(Array.from(sliceArray(volume, shape, 'y', 2).data)).toEqual([
        20, 21, 22, 23, 120, 121, 122, 123
    ]);
    expect(sliceArray(volume, shape, 'x', 1).shape).toEqual([3, 4]);
    expect(Array.from(sliceArray(volume, shape, 'z', 3).data)).toEqual([3, 13, 23, 103, 113, 123]);
});

test('complex values and frames slice alike', () => {
    const complex = {
        shape: [2, ...shape],
        complex: true,
        data: Float64Array.from({ length: 96 }, (_, k) => k)
    };
    const plane = sliceArray(complex, shape, 'x', 1, true);
    expect(plane.shape).toEqual([2, 3, 4]);
    // Frame 1, x = 1, y = 0, z = 0 is point 24 + 12, its real part at 72.
    expect(plane.data[24]).toBe(72);
    expect(plane.data[25]).toBe(73);
});

test("a volume's plane is renamed as a 2D map's", () => {
    const grid = { 'grid.x': axis(2), 'grid.y': axis(3), 'grid.z': axis(4) };
    const out = sliceArrays({ ...grid, x: volume }, shape, 'z', 0);
    expect(out['grid.x'].data.length).toBe(2);
    expect(out['grid.z'].data.length).toBe(3);
    expect(out['grid.y']).toBeUndefined();
    expect(out.x.shape).toEqual([2, 3]);
});

test('a line of points becomes a line along its axis', () => {
    const line: [number, number, number] = [1, 1, 4];
    expect(lineAxis(line)).toBe('z');
    const values = { shape: [1, 1, 4], complex: false, data: Float64Array.of(1, 2, 3, 4) };
    const out = sliceArrays(
        { 'grid.x': axis(1), 'grid.y': axis(1), 'grid.z': axis(4), x: values },
        line,
        'y',
        0
    );
    expect(out.x.shape).toEqual([4]);
    expect(out['grid.z'].data.length).toBe(4);
});

test('a plane monitor opens across its thin axis', () => {
    expect(defaultNormal([5, 1, 7])).toBe('y');
    expect(defaultNormal([1, 5, 7])).toBe('x');
    expect(defaultNormal([5, 6, 7])).toBe('y');
});

test('an inverse map undoes its map', () => {
    const map: Affine3 = {
        m: [
            [0, -2, 0],
            [1, 0, 0],
            [0, 0, 3]
        ],
        o: [1, 2, 3]
    };
    const back = invert3(map)!;
    const p = apply3(back, apply3(map, [4, 5, 6]));
    p.forEach((v, a) => expect(v).toBeCloseTo([4, 5, 6][a], 12));
});

test('solids hold the points inside them', () => {
    const cylinder = {
        kind: 'cylinder' as const,
        start: [0, 0, 0] as [number, number, number],
        end: [0, 0, 10] as [number, number, number],
        radius: 2,
        inner: 1
    };
    expect(insideSolid(cylinder, [1.5, 0, 5])).toBe(true);
    expect(insideSolid(cylinder, [0.5, 0, 5])).toBe(false);
    expect(insideSolid(cylinder, [1.5, 0, 11])).toBe(false);
    const ball = {
        kind: 'ellipsoid' as const,
        center: [0, 0, 0] as [number, number, number],
        radii: [1, 2, 3] as [number, number, number]
    };
    expect(insideSolid(ball, [0, 1.9, 0])).toBe(true);
    expect(insideSolid(ball, [0.9, 0, 1.5])).toBe(false);
});

test('a block of cells has one loop of four corners, a hole one more', () => {
    const block = Uint8Array.from({ length: 16 }, (_, k) => {
        const [i, j] = [Math.floor(k / 4), k % 4];
        return i >= 1 && i <= 2 && j >= 1 && j <= 2 ? 1 : 0;
    });
    const loops = rasterLoops(block, 4, 4);
    expect(loops.length).toBe(1);
    expect(loops[0].length).toBe(4);
    const frame = Uint8Array.from({ length: 9 }, (_, k) => (k === 4 ? 0 : 1));
    expect(rasterLoops(frame, 3, 3).length).toBe(2);
});
