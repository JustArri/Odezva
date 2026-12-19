import { expect, test } from 'bun:test';
import { copyMaps, copyNumberName } from '$lib/copies';
import type { CopyInfo } from '$lib/nodes';
import type { ProjectDetails } from '$lib/generated/editor/models';
import { bodyCopies, drawnBodies, leafWorld3 } from '$lib/tree';
import { apply3, type Vec3 } from '$lib/solids';

const value = (v: number) => ({
    expression: String(v),
    value: { kind: 'value' as const, value: v }
});
const common = { id: 1, name: 'cell', path: 'cell', enabled: true, index: 0, transform: {} };

const close = (a: Vec3, b: Vec3) => a.forEach((v, i) => expect(v).toBeCloseTo(b[i], 12));

test('C4v about z turns +x towards +y, then mirrors y as the editor does', () => {
    const node = {
        ...common,
        kind: 'symmetric',
        group: 'C4v',
        axis: 'z',
        origin: { x: value(1), y: value(1) }
    } as CopyInfo;
    const maps = copyMaps(node)!;
    expect(maps.length).toBe(8);
    const images = maps.map(({ map }) => apply3(map, [2, 1.5, 0.3]));
    close(images[0], [2, 1.5, 0.3]);
    close(images[1], [0.5, 2, 0.3]);
    close(images[4], [2, 0.5, 0.3]);
});

test('arrays step each direction in turn, and counts must be whole', () => {
    const array = (count: number) =>
        ({
            ...common,
            kind: 'array',
            steps: [
                { count: value(count), step: { x: value(1) } },
                { count: value(2), step: { x: value(0.5), y: value(2) } }
            ]
        }) as CopyInfo;
    const maps = copyMaps(array(3))!;
    expect(maps.length).toBe(6);
    expect(maps[5].index).toEqual([2, 1]);
    close(apply3(maps[5].map, [0, 0, 0]), [2.5, 2, 0]);
    expect(copyMaps(array(2.5))).toBe(null);
});

test('graded copies draw with their own fields', () => {
    const box = (x1: number) => ({
        type: 'box',
        min: { x: value(0), z: value(0) },
        max: { x: value(x1), z: value(1) }
    });
    const details = {
        domain: { dimension: 'two', padding: {} },
        geometry: [
            {
                ...common,
                kind: 'array',
                name: 'row',
                parent: null,
                steps: [{ count: value(3), step: { x: value(10) } }]
            },
            {
                ...common,
                id: 2,
                kind: 'object',
                name: 'bar',
                parent: 1,
                material: 1,
                shape: box(1)
            }
        ],
        graded_copies: [
            {
                id: 2,
                copies: [0, 1, 2].map((i) => ({ index: [[i]], shape: box(1 + i), transform: {} }))
            }
        ],
        elements: [],
        excitations: [],
        outputs: []
    } as unknown as ProjectDetails;
    const [drawn] = drawnBodies(details);
    const leaves = bodyCopies(drawn.body);
    expect(leaves.length).toBe(3);
    const right = (leaf: (typeof leaves)[number]) => {
        const shape = leaf.object.shape as { max: { x: { value: { value: number } } } };
        return apply3(leafWorld3(details, leaf)!, [shape.max.x.value.value, 0, 0])[0];
    };
    expect(leaves.map(right)).toEqual([1, 12, 23]);
});

test('excitation copies are named as the model numbers them', () => {
    const node = (id: number, parent: number | null, count: number, excitations?: 'copy') => ({
        ...common,
        id,
        name: `n${id}`,
        parent,
        kind: 'array',
        excitations,
        steps: [{ count: value(count), step: { x: value(10) } }]
    });
    const details = {
        geometry: [node(1, null, 2, 'copy'), node(2, 1, 3), node(3, 2, 3, 'copy')]
    } as unknown as ProjectDetails;
    // Outer 2 × inner 3, the middle node copying no excitations.
    expect(copyNumberName(details, 'feed', 3, 0, true)).toBe('feed[0][0]');
    expect(copyNumberName(details, 'feed', 3, 4, true)).toBe('feed[1][1]');
    expect(copyNumberName(details, 'feed', 3, 6, true)).toBe('feed, copy 6');
    expect(copyNumberName(details, 'probe', 3, 4, false)).toBe('probe[0][1][1]');
    expect(copyNumberName(details, 'feed', null, 0, true)).toBe('feed');
});
