import { expect, test } from 'bun:test';
import { besidePoint, boxRegion, middlePoint, pointSource, pointText, regionText } from './points';
import type { Dimension, ExprInfo, ProjectDetails } from '$lib/generated/editor/models';

const v = (value: number): ExprInfo => ({
    expression: String(value),
    value: { kind: 'value', value }
});

const empty = (dimension: Dimension) =>
    ({
        domain: { dimension, padding: {} },
        geometry: [],
        groups: []
    }) as unknown as ProjectDetails;

test('points give the axes of their dimension', () => {
    const point = { x: v(1), y: v(2), z: v(3) };
    expect(pointText(point, 'one')).toBe('z = 3');
    expect(pointText(point, 'two')).toBe('(1, 3)');
    expect(pointText(point, 'three')).toBe('(1, 2, 3)');
    expect(pointSource({ z: v(3) }, 'three')).toEqual({ x: '0', y: '0', z: '3' });
});

test('regions read as their ends', () => {
    const region = { min: { x: v(0), y: v(0), z: v(0) }, max: { x: v(1), y: v(2), z: v(3) } };
    expect(regionText(region, 'one')).toBe('z 0 to 3');
    expect(regionText(region, 'three')).toBe('(0, 0, 0) to (1, 2, 3)');
});

test('without objects, new points sit at 0 and regions span 0 to 1', () => {
    for (const dimension of ['two', 'three'] as const) {
        const details = empty(dimension);
        const axes = dimension === 'two' ? ['x', 'z'] : ['x', 'y', 'z'];
        expect(Object.keys(middlePoint(details))).toEqual(axes);
        const region = boxRegion(details);
        expect(Object.values(region.min)).toEqual(axes.map(() => '0'));
        expect(Object.values(region.max)).toEqual(axes.map(() => '1'));
    }
});

test('a new port starts a millimeter along x per port beside the first', () => {
    const details = { units: { length: 'mm' } } as unknown as ProjectDetails;
    expect(besidePoint(details, { x: '2', y: '0', z: '5' }, 2)).toEqual({
        x: '2 + 2',
        y: '0',
        z: '5'
    });
    const microns = { units: { length: 'um' } } as unknown as ProjectDetails;
    expect(besidePoint(microns, { y: '0' }, 1)).toEqual({ x: '1000', y: '0' });
});
