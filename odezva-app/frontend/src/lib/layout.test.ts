import { expect, test } from 'bun:test';
import type { BoardView } from '$lib/generated/editor/models';
import { inside, isNumber, openEnds, snap, targets } from './layout';

const square = (x0: number, y0: number, x1: number, y1: number) => [
    [x0, y0],
    [x1, y0],
    [x1, y1],
    [x0, y1]
];

const view = (paths: BoardView['drawn']): BoardView => ({
    file_name: '',
    source: '',
    layers: [],
    nets: [],
    outline: [square(0, 0, 20, 10)],
    copper: [
        { layer: 'F.Cu', net: 'RF', z: 1.5, outline: square(2, 4, 12, 6), node: 7 },
        { layer: 'F.Cu', net: 'RF', z: 1.5, outline: square(11, 3, 13, 7), node: 8 },
        { layer: 'F.Cu', net: 'GND', z: 1.5, outline: square(0, 8, 20, 10), node: 9 }
    ],
    barrels: [],
    footprints: [],
    anchors: [
        { name: 'C1.1', point: [12, 5, 1.5] },
        { name: 'C1.1@B.Cu', point: [12, 5, 0] }
    ],
    notes: [],
    drawn: paths
});

test('a click snaps to a pad on its layer, else to the grid', () => {
    const v = view({ paths: [], features: [], issues: [], warnings: [] });
    const found = targets(v, 1, 1.5);
    expect(found.map((t) => t.label)).toEqual(['pad C1.1']);
    expect(snap([12.2, 5.1], found, 0.5, 1)).toEqual({
        at: [12, 5],
        anchor: { node: 1, at: 'C1.1' },
        label: 'pad C1.1'
    });
    expect(snap([9.7, 5.2], found, 0.5, 0.5).at).toEqual([9.5, 5]);
    expect(targets(v, 1, 0)[0].anchor.at).toBe('C1.1@B.Cu');
    const withEnds = view({
        paths: [],
        features: [
            { node: 7, name: 'end', point: [12, 5, 1.5] },
            { node: 7, name: 'corner 1', point: [5, 5, 1.5] }
        ],
        issues: [],
        warnings: []
    });
    const all = targets(withEnds, 1, 1.5);
    expect(all.map((t) => t.label)).toEqual(['pad C1.1', 'end']);
    expect(snap([12, 5], all, 0.5, 1).label).toBe('pad C1.1');
});

test('ends on their net without an anchor, or on nothing, are flagged', () => {
    const v = view({
        paths: [
            {
                node: 7,
                layer: 'F.Cu',
                net: 'RF',
                width: 2,
                points: [
                    [1, 5],
                    [5, 5],
                    [12, 5]
                ]
            }
        ],
        features: [],
        issues: [],
        warnings: []
    });
    // Its start is within its half width of the board's edge, where a port goes.
    expect(openEnds(v, () => false)).toEqual([{ node: 7, end: 'end', at: [12, 5], kind: 'loose' }]);
    expect(openEnds(v, (_, end) => end === 'end')).toEqual([]);
    const open = view({
        paths: [
            {
                node: 7,
                layer: 'F.Cu',
                net: 'RF',
                width: 0.5,
                points: [
                    [3, 5],
                    [15, 5]
                ]
            }
        ],
        features: [],
        issues: [],
        warnings: []
    });
    expect(openEnds(open, () => false).map((e) => e.kind)).toEqual(['open', 'open']);
});

test('a loop holds what is inside it', () => {
    expect(inside(square(0, 0, 2, 2), [1, 1])).toBe(true);
    expect(inside(square(0, 0, 2, 2), [3, 1])).toBe(false);
});

test('only plain numbers are dragged', () => {
    expect(isNumber('1.25')).toBe(true);
    expect(isNumber('-3')).toBe(true);
    expect(isNumber('w/2')).toBe(false);
});
