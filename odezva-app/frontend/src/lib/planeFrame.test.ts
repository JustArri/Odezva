import { expect, test } from 'bun:test';
import { intoXZ, inverse, renameAxes } from './planeFrame';

test('a sheet profile in x–y goes to x–z and back', () => {
    const map = intoXZ(['x', 'y']);
    const profile = {
        type: 'polygon',
        points: [{ x: '0', y: '1', through: { x: '2', y: '3' } }],
        bevels: [{ edges: ['x_max·y_min', 'all'], fillet: '1' }]
    };
    const framed = renameAxes(profile, map);
    expect(framed).toEqual({
        type: 'polygon',
        points: [{ x: '0', z: '1', through: { x: '2', z: '3' } }],
        bevels: [{ edges: ['x_max·z_min', 'all'], fillet: '1' }]
    });
    expect(renameAxes(framed, inverse(map))).toEqual(profile);
});

test('a sheet profile in y–z swaps without collisions', () => {
    const map = intoXZ(['y', 'z']);
    const center = { y: 'a', z: 'b' };
    expect(renameAxes(center, map)).toEqual({ x: 'a', z: 'b' });
    expect(renameAxes(renameAxes(center, map), inverse(map))).toEqual(center);
});
