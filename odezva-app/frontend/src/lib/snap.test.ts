import { expect, test } from 'bun:test';
import { features, nearestOn, shifted, snapMove } from './snap';
import type { Outline } from './shapes';
import type { XZ } from './transform';

const box = (x0: number, z0: number, x1: number, z1: number): Outline => ({
    kind: 'polygon',
    points: [
        [x0, z0],
        [x1, z0],
        [x1, z1],
        [x0, z1]
    ]
});

const close = (a: XZ, b: XZ) => Math.hypot(a[0] - b[0], a[1] - b[1]) < 1e-9;

test('corners meet corners', () => {
    const moving = features(box(0, 0, 1, 1));
    const still = features(box(1.2, 0.1, 3, 3));
    const snap = snapMove([moving], [still], 0.5)!;
    expect(snap.kind).toBe('point');
    expect(close(snap.shift, [0.2, 0.1])).toBe(true);
    expect(close(snap.at, [1.2, 0.1])).toBe(true);
});

test('points win over nearer edges', () => {
    const moving = features(box(0, 0, 1, 1));
    // The right edge is 0.05 from x = 1.05, the corner (1.05, 1.3) farther.
    const still = features(box(1.05, 1.3, 3, 3));
    const snap = snapMove([moving], [still], 0.4)!;
    expect(snap.kind).toBe('point');
    expect(close(snap.shift, [0.05, 0.3])).toBe(true);
});

test('a corner slides onto an edge, and an edge onto a corner', () => {
    const moving = features(box(0, 0, 1, 1));
    // An edge at x = 1.1 whose corners and middle are far from the box.
    const wall = features({
        kind: 'polygon',
        points: [
            [1.1, -10],
            [5, -10],
            [5, 20],
            [1.1, 20]
        ]
    });
    const onto = snapMove([moving], [wall], 0.3)!;
    expect(onto.kind).toBe('edge');
    expect(close(onto.shift, [0.1, 0])).toBe(true);

    // A still spike whose tip is near the moving box's bottom edge.
    const spike = features({
        kind: 'polygon',
        points: [
            [0.2, -0.15],
            [0.1, -3],
            [0.3, -3]
        ]
    });
    const back = snapMove([moving], [spike], 0.2)!;
    expect(back.kind).toBe('edge');
    expect(close(back.shift, [0, -0.15])).toBe(true);
});

test('nothing within the tolerance is no snap', () => {
    const moving = features(box(0, 0, 1, 1));
    expect(snapMove([moving], [features(box(3, 3, 4, 4))], 0.5)).toBe(null);
});

test('circles snap by their center and quarter points', () => {
    const circle: Outline = {
        kind: 'ellipse',
        center: [5, 5],
        axes: [
            [2, 0],
            [0, 2]
        ]
    };
    const f = features(circle);
    for (const p of [
        [5, 5],
        [7, 5],
        [5, 7],
        [3, 5],
        [5, 3]
    ] as XZ[])
        expect(f.points.some((q) => close(p, q))).toBe(true);
    // The box's corner sits 0.05 outside the arc at 45°, far from the circle's points.
    const moving = shifted(features(box(0, 0, 1, 1)), [6.45, 6.45]);
    const snap = snapMove([moving], [f], 0.1);
    expect(snap?.kind).toBe('edge');
});

test('sectors give their corners', () => {
    const sector: Outline = {
        kind: 'ring',
        center: [0, 0],
        axes: [
            [1, 0],
            [0, 1]
        ],
        inner: 1,
        outer: 2,
        sector: { start: 0, sweep: Math.PI / 2 }
    };
    const f = features(sector);
    for (const p of [
        [1, 0],
        [2, 0],
        [0, 1],
        [0, 2]
    ] as XZ[])
        expect(f.points.some((q) => close(p, q))).toBe(true);
});

test('nearest points stay on the segment', () => {
    const segment: [XZ, XZ] = [
        [0, 0],
        [2, 0]
    ];
    expect(close(nearestOn(segment, [1, 5]), [1, 0])).toBe(true);
    expect(close(nearestOn(segment, [-3, 1]), [0, 0])).toBe(true);
    expect(close(nearestOn(segment, [9, 1]), [2, 0])).toBe(true);
});
