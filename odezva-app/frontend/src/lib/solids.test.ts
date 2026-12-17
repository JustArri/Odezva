import { expect, test } from 'bun:test';
import { apply3, compose3, placedBounds, solid, solidBounds, transform3 } from './solids';
import type { ExprInfo, ShapeExprInfo } from '$lib/generated/editor/models';

const v = (value: number): ExprInfo => ({
    expression: String(value),
    value: { kind: 'value', value }
});
const at = (x: number, y: number, z: number) => ({ x: v(x), y: v(y), z: v(z) });
const close = (a: number[], b: number[]) =>
    a.forEach((value, i) => expect(value).toBeCloseTo(b[i]));

test('transforms scale and rotate about their origin, then translate, as the model does', () => {
    const map = transform3({
        translate: { x: v(10), z: v(0) },
        rotate: v(90),
        scale: { x: v(2) },
        origin: { x: v(1), z: v(1) }
    })!;
    // (2, 1) is 1 right of the pivot; scaled to 2 right, turned to 2 up.
    close(apply3(map, [2, 0, 1]), [11, 0, 3]);
    close(apply3(map, [1, 0, 1]), [11, 0, 1]);
});

test('rotations about z and x turn +x to +y and +y to +z', () => {
    close(apply3(transform3({ rotate: v(90), axis: 'z' })!, [1, 0, 0]), [0, 1, 0]);
    close(apply3(transform3({ rotate: v(90), axis: 'x' })!, [0, 1, 0]), [0, 0, 1]);
});

test('composed maps apply the inner first', () => {
    const shift = transform3({ translate: { x: v(1) } })!;
    const turn = transform3({ rotate: v(90) })!;
    close(apply3(compose3(turn, shift), [0, 0, 0]), [0, 0, 1]);
    close(apply3(compose3(shift, turn), [0, 0, 0]), [1, 0, 0]);
});

test('a slanted cylinder reaches the radius across its axis only', () => {
    const shape: ShapeExprInfo = {
        type: 'cylinder',
        start: at(0, 0, 0),
        end: at(0, 0, 10),
        radius: v(2)
    };
    const bounds = solidBounds(solid(shape)!);
    close(bounds.min, [-2, -2, 0]);
    close(bounds.max, [2, 2, 10]);
});

test('an extrusion along x reads its profile as y and z', () => {
    const shape: ShapeExprInfo = {
        type: 'extrusion',
        axis: 'x',
        from: v(1),
        to: v(3),
        profile: { type: 'box', min: { y: v(4), z: v(5) }, max: { y: v(6), z: v(9) } }
    };
    const bounds = solidBounds(solid(shape)!);
    close(bounds.min, [1, 4, 5]);
    close(bounds.max, [3, 6, 9]);
});

test('a turned box is bounded by its turned corners', () => {
    const turn = transform3({ rotate: v(90), axis: 'z' })!;
    const bounds = placedBounds({ min: [0, 0, 0], max: [2, 1, 1] }, turn);
    close(bounds.min, [-1, 0, 0]);
    close(bounds.max, [0, 2, 1]);
});
