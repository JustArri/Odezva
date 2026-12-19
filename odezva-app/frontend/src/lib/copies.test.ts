import { expect, test } from 'bun:test';
import { copyMaps } from '$lib/copies';
import type { CopyInfo } from '$lib/nodes';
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
