import { expect, test } from 'bun:test';
import type { NpyArray } from '$lib/api/npy';
import {
    fieldSymbol,
    frameAtPosition,
    timeAtPosition,
    fitAspect,
    frameOf,
    isMap2d,
    phases,
    phaseValues,
    mapRange,
    mapValues,
    nearest,
    pixelBrackets,
    valueAt,
    rasterize,
    signed,
    ticks
} from './fieldMap';
import { colormapColor, colormaps, colormapsOf, colormapTable, type ColormapId } from './colormaps';

function complex(shape: number[], values: [number, number][]): NpyArray {
    return { shape, complex: true, data: Float64Array.from(values.flat()) };
}

function real(values: number[]): NpyArray {
    return { shape: [values.length], complex: false, data: Float64Array.from(values) };
}

test('a field on an x–z grid is a map, a field along z is not', () => {
    const field = complex(
        [2, 3],
        [
            [1, 0],
            [0, 0],
            [0, 0],
            [0, 0],
            [0, 0],
            [0, 0]
        ]
    );
    expect(isMap2d({ 'grid.x': real([0, 1]), 'grid.z': real([0, 1, 2]), y: field })).toBe(true);
    expect(
        isMap2d({
            'grid.z': real([0, 1, 2]),
            y: complex(
                [3],
                [
                    [1, 0],
                    [0, 0],
                    [0, 0]
                ]
            )
        })
    ).toBe(false);
});

test('parts and the magnitude of complex components', () => {
    const x = complex(
        [1, 2],
        [
            [3, 4],
            [0, -2]
        ]
    );
    const z = complex(
        [1, 2],
        [
            [0, 0],
            [0, 2]
        ]
    );
    expect(Array.from(mapValues({ x, z }, 'x', 're')).join()).toBe('3,0');
    expect(Array.from(mapValues({ x, z }, 'x', 'im')).join()).toBe('4,-2');
    expect(Array.from(mapValues({ x, z }, 'x', 'abs')).join()).toBe('5,2');
    expect(Array.from(mapValues({ x, z }, 'magnitude', 're')).join()).toBe(`5,${Math.SQRT2 * 2}`);
});

test('real components have no imaginary part', () => {
    const y: NpyArray = { shape: [1, 2], complex: false, data: Float64Array.from([-3, 4]) };
    expect(Array.from(mapValues({ y }, 'y', 'im')).join()).toBe('0,0');
    expect(Array.from(mapValues({ y }, 'y', 'abs')).join()).toBe('3,4');
    expect(Array.from(mapValues({ y }, 'magnitude', 'abs')).join()).toBe('3,4');
});

test('a single line of points is not a map', () => {
    const line = complex(
        [1, 2],
        [
            [1, 0],
            [0, 0]
        ]
    );
    expect(isMap2d({ 'grid.x': real([0]), 'grid.z': real([0, 1]), y: line })).toBe(false);
});

test('signed values get a range symmetric about zero', () => {
    expect(mapRange([-1, 3], true).join()).toBe('-3,3');
    expect(mapRange([1, 3], false).join()).toBe('0,3');
    expect(mapRange([0, 0], false).join()).toBe('0,1');
    // A lone spike saturates instead of setting the range.
    const spiked = Array.from({ length: 1000 }, (_, i) => (i === 500 ? 1e6 : 1 + (i % 10)));
    expect(mapRange(spiked, false)[1]).toBe(10);
    expect(mapRange([0, 0, 5], false).join()).toBe('0,5');
});

test('the nearest coordinate of an uneven grid', () => {
    const coords = [0, 1, 1.5, 4];
    expect(nearest(coords, -2)).toBe(0);
    expect(nearest(coords, 1.3)).toBe(2);
    expect(nearest(coords, 2.6)).toBe(2);
    expect(nearest(coords, 2.8)).toBe(3);
    expect(nearest(coords, 9)).toBe(3);
});

test('a diverging map has its neutral midpoint at zero', () => {
    expect(colormapColor(0.5, 'blue_red', false).join()).toBe('239,239,239');
    expect(colormapColor(-1, 'blue', false).join()).toBe(colormapColor(0, 'blue', false).join());
    for (const [id] of colormapsOf('diverging')) {
        const table = colormapTable(id, false);
        const middle = Array.from(table.slice(3 * 128, 3 * 128 + 3));
        expect(middle.join()).toBe(colormapColor(0.5, id, false).join());
        expect(Math.max(...middle) - Math.min(...middle) < 16).toBe(true);
    }
});

test('every map runs from its first color to its last', () => {
    for (const id of Object.keys(colormaps) as ColormapId[]) {
        for (const dark of [false, true]) {
            const table = colormapTable(id, dark);
            expect(Array.from(table.slice(0, 3)).join()).toBe(colormapColor(0, id, dark).join());
            expect(Array.from(table.slice(-3)).join()).toBe(colormapColor(1, id, dark).join());
        }
    }
    expect(colormapColor(0, 'viridis', false).join()).toBe('68,1,84');
    expect(colormapColor(1, 'viridis', true).join()).toBe('253,231,37');
    expect(colormapColor(0.5, 'rainbow', false).join()).toBe('0,255,0');
});

test('rasterized maps put x to the right and z up', () => {
    // [nx = 2, nz = 2]: only x = 1, z = 0 is lit.
    const pixels = rasterize([0, 0, 1, 0], [0, 1], [0, 1], 2, 2, [0, 1], 'blue', false);
    const lit = colormapColor(1, 'blue', false).join();
    const pixel = (r: number, c: number) =>
        Array.from(pixels.slice(4 * (2 * r + c), 4 * (2 * r + c) + 3)).join();
    expect(pixel(1, 1)).toBe(lit);
    expect(pixel(0, 1) === lit).toBe(false);
    expect(pixel(1, 0) === lit).toBe(false);
});

test('smooth maps blend between grid points', () => {
    // Along x from 0 to 1 over four pixels, at centers 1/8, 3/8, 5/8 and 7/8.
    const { index, weight } = pixelBrackets([0, 1], 0, 1, 4);
    expect(Array.from(index).join()).toBe('0,0,0,0');
    expect(Array.from(weight).join()).toBe('0.125,0.375,0.625,0.875');
    const nearest = rasterize([0, 0, 1, 1], [0, 1], [0, 1], 4, 1, [0, 1], 'gray', false);
    const smooth = rasterize([0, 0, 1, 1], [0, 1], [0, 1], 4, 1, [0, 1], 'gray', false, true);
    const reds = (pixels: Uint8ClampedArray) => [0, 1, 2, 3].map((c) => pixels[4 * c]);
    expect(new Set(reds(nearest)).size).toBe(2);
    expect(new Set(reds(smooth)).size).toBe(4);
});

test('smooth maps blend only within a material and leave conductors clear', () => {
    // Node x = 0 of material 3, x = 1 of material 4: no blend across them.
    const values = [0.2, 0.2, 1, 1];
    const regions = [3, 3, 4, 4];
    const draw = (blank: Set<number> | null) =>
        rasterize(values, [0, 1], [0, 1], 4, 1, [0, 1], 'gray', false, true, regions, blank);
    const pixels = draw(null);
    const reds = [0, 1, 2, 3].map((c) => pixels[4 * c]);
    expect(reds[0]).toBe(reds[1]);
    expect(reds[2]).toBe(reds[3]);
    expect(reds[0] < reds[2]).toBe(true);
    const blanked = draw(new Set([4]));
    expect([0, 1, 2, 3].map((c) => blanked[4 * c + 3]).join()).toBe('255,255,0,0');
});

test('per-pixel materials keep a round object round on a coarse grid', () => {
    // Nodes x = 0, 1, 2: materials 1 (field 0.5), 2 (a conductor, 0) and 1 (0.5).
    // The geometry puts the conductor only in pixel 3 of six.
    const values = [0.5, 0.5, 0, 0, 0.5, 0.5];
    const regions = [1, 1, 2, 2, 1, 1];
    const draw = (pixelRegions: number[] | null) =>
        rasterize(
            values,
            [0, 1, 2],
            [0, 1],
            6,
            1,
            [0, 1],
            'gray',
            false,
            true,
            regions,
            new Set([2]),
            pixelRegions
        );
    const alpha = (pixels: Uint8ClampedArray) =>
        [0, 1, 2, 3, 4, 5].map((c) => pixels[4 * c + 3]).join();
    // The nearest node's material blanks half the width...
    expect(alpha(draw(null))).toBe('255,255,0,0,0,255');
    // ...while the geometry's blanks only its pixels, and those beside it take
    // the field of their own material, not the conductor's zero.
    const kept = draw([1, 1, 1, 2, 1, 1]);
    expect(alpha(kept)).toBe('255,255,255,0,255,255');
    expect(kept[4 * 2]).toBe(kept[0]);
});

test('peak and RMS over a period match sampling the phase', () => {
    // A vector with Ex = 1 + 0.5j and Ez = 0.3 − 0.8j at one point.
    const fields = {
        x: { shape: [1, 1], complex: true, data: new Float64Array([1, 0.5]) },
        z: { shape: [1, 1], complex: true, data: new Float64Array([0.3, -0.8]) }
    };
    const samples = Array.from(phases(3600), (phase) => phaseValues(fields, 'magnitude', phase)[0]);
    const peak = Math.max(...samples);
    const rms = Math.sqrt(samples.reduce((sum, v) => sum + v * v, 0) / samples.length);
    expect(mapValues(fields, 'magnitude', 'peak')[0]).toBeCloseTo(peak, 6);
    expect(mapValues(fields, 'magnitude', 'rms')[0]).toBeCloseTo(rms, 9);
    expect(mapValues(fields, 'x', 'rms')[0]).toBeCloseTo(Math.hypot(1, 0.5) / Math.SQRT2, 12);
});

test('equal aspect fits the box', () => {
    const wide = fitAspect(4, 1, 400, 400);
    expect(`${wide.width}x${wide.height}`).toBe('400x100');
    const tall = fitAspect(1, 2, 400, 300);
    expect(`${tall.width}x${tall.height}`).toBe('150x300');
});

test('ticks are round and inside the range', () => {
    expect(ticks(0, 1, 5).join()).toBe('0,0.2,0.4,0.6,0.8,1');
    expect(ticks(-3, 7, 5).join()).toBe('-2,0,2,4,6');
});

test('fields are named by their unit', () => {
    expect(fieldSymbol('V/m')).toBe('E');
    expect(fieldSymbol('A/m')).toBe('H');
    expect(fieldSymbol('W/m²')).toBe('');
});

test('a series on an x–z grid is a map of frames', () => {
    const series: NpyArray = {
        shape: [3, 2, 2],
        complex: false,
        data: Float64Array.from([0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8])
    };
    const grid = { 'grid.x': real([0, 1]), 'grid.z': real([0, 1]) };
    expect(isMap2d({ ...grid, y: series }, true)).toBe(true);
    expect(isMap2d({ ...grid, y: series })).toBe(false);
    const frame = frameOf(series, 1);
    expect(frame.shape.join()).toBe('2,2');
    expect(Array.from(frame.data).join()).toBe('1,2,3,4');
    expect(isMap2d({ ...grid, values: frame })).toBe(true);
});

test('signed values are found', () => {
    expect(signed([0, 1, 2])).toBe(false);
    expect(signed([0, -1e-9])).toBe(true);
});

test('a phase frame is Re{c·e^{jφ}}', () => {
    const field: NpyArray = { shape: [1, 2], complex: true, data: Float64Array.from([1, 2, 3, 4]) };
    const round = (values: Float64Array) => Array.from(values, (v) => Math.round(v * 1e9) / 1e9);
    expect(round(phaseValues({ y: field }, 'y', 0)).join()).toBe('1,3');
    expect(round(phaseValues({ y: field }, 'y', -90)).join()).toBe('2,4');
    expect(round(phaseValues({ y: field }, 'y', 180)).join()).toBe('-1,-3');
    // A circularly polarized field keeps its magnitude through the period.
    const x: NpyArray = { shape: [1, 1], complex: true, data: Float64Array.from([1, 0]) };
    const z: NpyArray = { shape: [1, 1], complex: true, data: Float64Array.from([0, 1]) };
    expect(round(phaseValues({ x, z }, 'magnitude', 37)).join()).toBe('1');
});

test('the phases of a period leave out 360°', () => {
    expect(Array.from(phases(4)).join()).toBe('0,90,180,270');
});

const series: NpyArray = {
    shape: [3, 2],
    complex: false,
    data: Float64Array.from([0, 10, 2, 20, 4, 40])
};

test('frameAtPosition: a whole position is that frame', () => {
    expect(Array.from(frameAtPosition(series, 1).data)).toEqual([2, 20]);
});

test('frameAtPosition: between frames it blends the two around it', () => {
    expect(Array.from(frameAtPosition(series, 1.25).data)).toEqual([2.5, 25]);
    expect(timeAtPosition([0, 1, 3], 1.5)).toBe(2);
});

test('frameAtPosition: past the last frame it holds the last', () => {
    expect(Array.from(frameAtPosition(series, 2.7).data)).toEqual([4, 40]);
    expect(timeAtPosition([0, 1, 3], 2.7)).toBe(3);
});

test('the value at a point blends its own material only', () => {
    const x = [0, 1];
    const z = [0, 1];
    // [x outer, z inner]: nodes (0,0), (0,1), (1,0), (1,1).
    const values = [0, 2, 4, 6];
    expect(valueAt(values, x, z, 0.5, 0.5, true)).toBeCloseTo(3);
    expect(valueAt(values, x, z, 0.4, 0.2, false)).toBe(0);
    // Node (1,1) is another material: the rest share its weight.
    const regions = [0, 0, 0, 1];
    expect(valueAt(values, x, z, 0.5, 0.5, true, regions, 0)).toBeCloseTo(2);
    expect(valueAt(values, x, z, 0.1, 0.1, true, regions, 1)).toBeCloseTo(6);
});
