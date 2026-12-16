import { expect, test } from 'bun:test';
import {
    formatPoints,
    outline,
    outlineBounds,
    parsePoints,
    placed,
    shapeIn,
    withField
} from './shapes';
import { affineOf, compose, inverse, apply } from './transform';
import type { ExprInfo, ShapeExprInfo } from '$lib/generated/editor/models';

const v = (value: number): ExprInfo => ({
    expression: String(value),
    value: { kind: 'value', value }
});
const at = (x: number, z: number) => ({ x: v(x), z: v(z) });

test('a box turned about its middle leans counterclockwise', () => {
    const shape: ShapeExprInfo = { type: 'box', min: at(-2, -0.1), max: at(2, 0.1) };
    const turn = affineOf({ translate: [0, 0], rotate: 90, scale: [1, 1], origin: [0, 0] });
    const bounds = outlineBounds(placed(outline(shape)!, turn));
    expect(bounds.x[1]).toBeCloseTo(0.1);
    expect(bounds.z[1]).toBeCloseTo(2);
});

test('transforms scale and rotate about their origin, then translate', () => {
    const map = affineOf({ translate: [10, 0], rotate: 90, scale: [2, 1], origin: [1, 1] });
    const [x, z] = apply(map, [2, 1]);
    expect(x).toBeCloseTo(11);
    expect(z).toBeCloseTo(3);
    const back = apply(compose(inverse(map)!, map), [3, 4]);
    expect(back[0]).toBeCloseTo(3);
    expect(back[1]).toBeCloseTo(4);
});

test('a scaled and turned ring sector keeps exact bounds', () => {
    const shape: ShapeExprInfo = {
        type: 'ring',
        center: at(0, 0),
        inner_radius: v(1),
        outer_radius: v(2),
        start_angle: v(0),
        end_angle: v(90)
    };
    const map = affineOf({ translate: [0, 0], rotate: 90, scale: [2, 1], origin: [0, 0] });
    const bounds = outlineBounds(placed(outline(shape)!, map));
    expect(bounds.x[0]).toBeCloseTo(-2);
    expect(bounds.x[1]).toBeCloseTo(0);
    expect(bounds.z[0]).toBeCloseTo(0);
    expect(bounds.z[1]).toBeCloseTo(4);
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
    const ring = shapeIn('ring', [0, 2], [0, 2]);
    const arc = withField(ring, 'start_angle', '30');
    expect(arc.type === 'ring' && arc.start_angle).toBe('30');
    const plain = withField(arc, 'start_angle', ' ');
    expect('start_angle' in plain).toBe(false);
});

test('pasted points read lines, spreadsheet columns and JSON', () => {
    const lines = parsePoints('x, z\n0, 0\n10\t0\n# apex\nmax(w, 4); h\n');
    expect(lines.map((p) => `${p.x}|${p.z}`).join(' ')).toBe('0|0 10|0 max(w, 4)|h');
    expect(parsePoints('1 2\n3 4\n5 6').length).toBe(3);
    const json = parsePoints('[[0, 0], [1, 0], {"x": "w", "z": 2}]');
    expect(json[2].x).toBe('w');
    expect(json[2].z).toBe('2');
    expect(formatPoints(lines)).toBe('0, 0\n10, 0\nmax(w, 4), h');
    const failure = (text: string) => {
        try {
            parsePoints(text);
            return '';
        } catch (error) {
            return (error as Error).message;
        }
    };
    expect(failure('0, 0\n1')).toBe("line 2 needs two values, x and z: '1'");
    expect(failure('0, 0\n1, 1')).toBe('a polygon needs at least 3 points, not 2');
});
