import { expect, test } from 'bun:test';
import { feature, gap, offsetsFor, placePoint, placed } from './anchors';
import type { ExprInfo, ProjectDetails } from '$lib/generated/editor/models';

const v = (value: number): ExprInfo => ({
    expression: String(value),
    value: { kind: 'value', value }
});

const box = (x0: number, z0: number, x1: number, z1: number) => ({
    type: 'box',
    min: { x: v(x0), z: v(z0) },
    max: { x: v(x1), z: v(z1) }
});

/** The core's test project: a cell turned by 90° and moved to (10, 0), its arm (0, 0)–(4, 2). */
const details = {
    domain: { dimension: 'two', padding: {} },
    geometry: [
        {
            id: 1,
            kind: 'group',
            name: 'cell',
            parent: null,
            index: 0,
            enabled: true,
            transform: { translate: { x: v(10), z: v(0) }, rotate: v(90) }
        },
        {
            id: 2,
            kind: 'object',
            name: 'arm',
            parent: 1,
            index: 0,
            enabled: true,
            material: 1,
            shape: box(0, 0, 4, 2),
            transform: {}
        },
        {
            id: 3,
            kind: 'object',
            name: 'probe',
            parent: 1,
            index: 1,
            enabled: true,
            material: 1,
            shape: box(0, 0, 1, 1),
            transform: {},
            top_level: true,
            placed_map: {
                matrix: [
                    [1, 0, 0],
                    [0, 1, 0],
                    [0, 0, 1]
                ],
                offset: [100, 0, 0]
            }
        }
    ],
    elements: [],
    excitations: [],
    outputs: []
} as unknown as ProjectDetails;

const near = (a: number[], b: number[]) => a.forEach((x, i) => expect(x).toBeCloseTo(b[i], 12));
const xz = (point: { x?: ExprInfo; z?: ExprInfo } | null) => [
    point!.x!.value.kind === 'value' ? point!.x!.value.value : NaN,
    point!.z!.value.kind === 'value' ? point!.z!.value.value : NaN
];

test('anchored and parented points sit where the model puts them', () => {
    const anchored = { anchor: { node: 2, at: 'x_max' }, z: v(0.5) };
    // 0.5 out of the x_max side, which the turn points along +z.
    near(xz(placePoint(details, anchored, null)), [9, 4.5]);
    near(xz(placePoint(details, { x: v(1), z: v(0) }, 1)), [10, 1]);
    // The turn swaps a region's corners along x.
    const monitor = placed(details, {
        parent: 1,
        kind: { region: { min: { x: v(0), z: v(0) }, max: { x: v(2), z: v(1) } } }
    });
    near(xz(monitor.kind.region.min), [9, 0]);
    near(xz(monitor.kind.region.max), [10, 2]);
    // Offsets back from where it should be.
    near(offsetsFor(details, anchored, null, [9, 0, 4.5])!, [0, 0, 0.5]);
});

test('features are named in any order', () => {
    const shape = box(0, 0, 4, 2) as never;
    expect(feature(shape, 'two', 'z_max·x_min')!.point).toEqual([0, 0, 2]);
    expect(feature(shape, 'two', 'x_max')!.face).toEqual([
        [4, 0, 0],
        [4, 0, 2]
    ]);
    expect(feature(shape, 'two', 'y_max')).toBe(null);
});

test('a gap spans where two faces overlap', () => {
    const ends = gap(
        [
            [0, 0, 11],
            [6, 0, 11]
        ],
        [
            [3, 0, 14],
            [9, 0, 14]
        ]
    );
    expect(ends).toEqual([
        [4.5, 0, 11],
        [4.5, 0, 14]
    ]);
    expect(
        gap(
            [
                [0, 0, 0],
                [1, 0, 0]
            ],
            [
                [2, 0, 1],
                [3, 0, 1]
            ]
        )
    ).toBe('the faces do not overlap');
});

test('every node has bounds anchors, and placed maps replace transforms', () => {
    const cell = { ...details.geometry[0], bounds: { min: [0, 0, 0], max: [4, 0, 2] } };
    const withBounds = {
        ...details,
        geometry: [cell, ...details.geometry.slice(1)]
    } as unknown as ProjectDetails;
    // The cell's bounds' top, (2, 2), turned and moved: z up along -x.
    near(xz(placePoint(withBounds, { anchor: { node: 1, at: 'z_max' } }, null)), [8, 2]);
    // A top-level node is where its placed map puts it, whatever holds it.
    near(xz(placePoint(details, { anchor: { node: 3, at: 'z_max' } }, null)), [100.5, 1]);
});
