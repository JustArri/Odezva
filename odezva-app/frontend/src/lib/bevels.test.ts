import { expect, test } from 'bun:test';
import { bevelEdges, bevelField, boxEdge, boxEdgeName, edgeBevels } from '$lib/bevels';
import type { Vec3 } from '$lib/bevels';

test('edge names, faces and all name the edges the core does', () => {
    for (let e = 0; e < 12; e++) expect(bevelEdges([boxEdgeName(e)], true)).toEqual([e]);
    expect(bevelEdges(['z_max·x_max'], true)).toEqual([boxEdge(1, 1, 1)]);
    expect(bevelEdges(['y_min'], true)?.length).toBe(4);
    expect(bevelEdges(['all'], true)?.length).toBe(12);
    expect(bevelEdges(['all'], false)?.length).toBe(4);
    expect(bevelEdges(['x_min·y_min'], false)).toBe(null);
    expect(bevelEdges(['x_min·x_max'], true)).toBe(null);
});

test('a filleted box rounds its edges and balls its corners', () => {
    const [min, max]: [Vec3, Vec3] = [
        [0, 0, 0],
        [2, 2, 2]
    ];
    const bevels = edgeBevels([{ edges: ['all'], fillet: 0.5, chamfer: null }], true)!;
    const inside = (p: Vec3) => bevelField(min, max, bevels, p)[0] <= 0;
    expect(inside([1, 1, 1])).toBe(true);
    expect(inside([0.05, 1, 0.05])).toBe(false);
    expect(inside([0.2, 1, 0.2])).toBe(true);
    // Beyond the ball, still within each edge's quarter rod.
    expect(inside([0.1, 0.1, 0.1])).toBe(false);
    const [value, normal] = bevelField(min, max, bevels, [0.5, 1, 0]);
    expect(value).toBeCloseTo(0, 12);
    expect(normal[2]).toBeCloseTo(-1, 12);
});

test('later bevels replace earlier ones on the same edge', () => {
    const bevels = edgeBevels(
        [
            { edges: ['all'], fillet: 0.5, chamfer: null },
            { edges: ['x_max·z_max'], fillet: null, chamfer: 0.2 }
        ],
        true
    )!;
    expect(bevels[boxEdge(1, 1, 1)]).toEqual({ fillet: false, size: 0.2 });
    expect(bevels[boxEdge(1, 0, 0)]).toEqual({ fillet: true, size: 0.5 });
});
