import { expect, test } from 'bun:test';
import { outline, outlineBounds, shapeIn, withField } from './shapes';
import type { ExprInfo, ShapeExprInfo } from '$lib/generated/editor/models';

const v = (value: number): ExprInfo => ({
    expression: String(value),
    value: { kind: 'value', value }
});
const at = (x: number, z: number) => ({ x: v(x), z: v(z) });

test('a rotated box turns counterclockwise about its middle', () => {
    const shape: ShapeExprInfo = {
        type: 'box',
        min: at(-2, -0.1),
        max: at(2, 0.1),
        rotation: v(90)
    };
    const bounds = outlineBounds(outline(shape)!);
    expect(bounds.x[1]).toBeCloseTo(0.1);
    expect(bounds.z[1]).toBeCloseTo(2);
});

test('a quarter ring sector bounds its arc', () => {
    const shape: ShapeExprInfo = {
        type: 'ring',
        center: at(0, 0),
        inner_radius: v(1),
        outer_radius: v(2),
        start_angle: v(0),
        end_angle: v(90)
    };
    const bounds = outlineBounds(outline(shape)!);
    expect(bounds.x[0]).toBeCloseTo(0);
    expect(bounds.x[1]).toBeCloseTo(2);
    expect(bounds.z[0]).toBeCloseTo(0);
    expect(bounds.z[1]).toBeCloseTo(2);
});

test('fields are set by their issue paths, and empty optional ones dropped', () => {
    const polygon = shapeIn('polygon', [0, 2], [0, 1]);
    const moved = withField(polygon, 'points[2].z', '5');
    expect(moved.type === 'polygon' && moved.points[2].z).toBe('5');
    const turned = withField(polygon, 'rotation', '30');
    expect(turned.type === 'polygon' && turned.rotation).toBe('30');
    const plain = withField(turned, 'rotation', ' ');
    expect('rotation' in plain).toBe(false);
});
