import { expect, test } from 'bun:test';
import {
    arcThrough,
    insetLoops,
    loopsContain,
    pathLine,
    polygonLoops,
    traceLoops
} from './contours';

const square = (h: number, c = 0) =>
    [
        [c - h, c - h],
        [c + h, c - h],
        [c + h, c + h],
        [c - h, c + h]
    ].map(([x, z]) => ({ at: [x, z] as [number, number] }));

test('leaves a hole out', () => {
    const loops = polygonLoops(square(2), [square(1)]);
    expect(loopsContain(loops, [1.5, 0])).toBe(true);
    expect(loopsContain(loops, [0, 0])).toBe(false);
});

test('bends an edge through its point', () => {
    const arc = arcThrough([1, 0], [0, 1], [-1, 0]);
    expect(arc?.kind === 'arc' && arc.radius).toBeCloseTo(1);
    expect(arc?.kind === 'arc' && arc.sweep).toBeCloseTo(Math.PI);
});

test('rounds a corner', () => {
    const points = square(1);
    points[2] = { ...points[2], fillet: 0.5 } as (typeof points)[number];
    const loops = polygonLoops(points, []);
    expect(loopsContain(loops, [0.95, 0.95])).toBe(false);
    expect(loopsContain(loops, [0.9, 0])).toBe(true);
});

test('fills a trace and its round ends once', () => {
    const line = pathLine([{ at: [0, 0] }, { at: [4, 0] }, { at: [4, 4] }]);
    const round = traceLoops(line, 0.5, false);
    expect(loopsContain(round, [2, 0.4])).toBe(true);
    expect(loopsContain(round, [-0.3, 0])).toBe(true);
    expect(loopsContain(round, [2, 1])).toBe(false);
    expect(loopsContain(traceLoops(line, 0.5, true), [-0.3, 0])).toBe(false);
});

test('moves the sides in', () => {
    const [loop] = insetLoops([square(1).map((p) => p.at)], 0.25);
    expect(loop[0][0]).toBeCloseTo(-0.75);
    expect(loop[2][1]).toBeCloseTo(0.75);
});
