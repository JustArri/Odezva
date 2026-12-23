import { expect, test } from 'bun:test';
import { sheetFaces, type SheetInfo } from './conductors';
import { signedArea } from './contours';
import type { ExprInfo, ShapeExprInfo } from '$lib/generated/editor/models';

const v = (value: number): ExprInfo => ({
    expression: String(value),
    value: { kind: 'value', value }
});

/** A sheet across z at height 1, whose profile lies in x and y. */
const sheet = (profile: ShapeExprInfo) =>
    ({ axis: 'z', at: v(1), profile }) as unknown as SheetInfo;
const xy = (x: number, y: number) => ({ x: v(x), y: v(y) });

test("a sheet's chamfered polygon corner is cut, not drawn square", () => {
    const corner = { ...xy(4, 0), chamfer: v(1) };
    const faces = sheetFaces(
        sheet({ type: 'polygon', points: [xy(0, 0), corner, xy(4, 4), xy(0, 4)] }),
        true
    )!;
    expect(faces.length).toBe(1);
    const outer = faces[0].outer;
    expect(outer.length).toBe(5);
    expect(outer.some(([x, y]) => x === 4 && y === 0)).toBe(false);
    expect(outer.every(([, , z]) => z === 1)).toBe(true);
});

test("a sheet's polygon keeps its hole and a filleted corner turns in chords", () => {
    const faces = sheetFaces(
        sheet({
            type: 'polygon',
            points: [xy(0, 0), { ...xy(6, 0), fillet: v(2) }, xy(6, 6), xy(0, 6)],
            holes: [[xy(2, 2), xy(4, 2), xy(4, 4), xy(2, 4)]]
        }),
        true
    )!;
    expect(faces.length).toBe(1);
    expect(faces[0].holes.length).toBe(1);
    expect(faces[0].outer.length > 6).toBe(true);
});

test("a sheet box's bevels name the edges in the sheet's own axes", () => {
    const faces = sheetFaces(
        sheet({
            type: 'box',
            min: xy(0, 0),
            max: xy(4, 2),
            bevels: [{ edges: ['x_max·y_max'], chamfer: v(1) }]
        } as unknown as ShapeExprInfo),
        true
    )!;
    const outer = faces[0].outer;
    expect(outer.length).toBe(5);
    expect(outer.some(([x, y]) => x === 4 && y === 2)).toBe(false);
    expect(outer.some(([x, y]) => x === 3 && y === 2)).toBe(true);
});

test('a sheet circle and a ring draw as round faces, the ring with its hole', () => {
    const circle = sheetFaces(sheet({ type: 'circle', center: xy(0, 0), radius: v(1) }), true)!;
    expect(circle[0].outer.length > 30).toBe(true);
    const ring = sheetFaces(
        sheet({ type: 'ring', center: xy(0, 0), inner_radius: v(1), outer_radius: v(2) }),
        true
    )!;
    expect(ring.length).toBe(1);
    expect(ring[0].holes.length).toBe(1);
    // Opposite turns, so a nonzero fill leaves the hole open.
    const turn = (loop: number[][]) => signedArea(loop.map(([x, y]) => [x, y]));
    expect(turn(ring[0].outer) * turn(ring[0].holes[0]) < 0).toBe(true);
});
