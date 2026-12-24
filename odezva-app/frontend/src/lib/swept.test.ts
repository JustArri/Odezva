import { expect, test } from 'bun:test';
import type { NodeInfo, ProjectDetails } from '$lib/generated/editor/models';
import { apply3, transform3 } from '$lib/solids';
import { sweptObject, type SweepInfo } from '$lib/swept';

const n = (value: number) => ({
    expression: String(value),
    value: { kind: 'value', value } as const
});
const common = { enabled: true, tags: [], transform: {}, index: 0 };

function project(sweep: Partial<SweepInfo>, sheetAxis: 'x' | 'z', profile: unknown) {
    const node = { ...common, id: 1, name: 'sweep', path: 'sweep', ...sweep } as SweepInfo;
    const sheet = {
        ...common,
        id: 2,
        name: 'profile',
        path: 'sweep/profile',
        parent: 1,
        kind: 'sheet',
        axis: sheetAxis,
        at: n(0),
        profile
    } as unknown as NodeInfo;
    return { node, details: { geometry: [node, sheet] } as unknown as ProjectDetails };
}

test('an extrude rises from its sheet by its height', () => {
    const box = { type: 'box', min: { x: n(0), y: n(0) }, max: { x: n(1), y: n(1) } };
    const { node, details } = project({ kind: 'extrude', height: n(3) }, 'z', box);
    const object = sweptObject(details, node)!;
    expect(object.shape.type).toBe('extrusion');
    if (object.shape.type !== 'extrusion') return;
    expect(object.shape.to.value).toEqual({ kind: 'value', value: 3 });
    expect(object.parent).toBe(1);
});

test('a revolve of a sheet across the radial axis is mirrored back onto it', () => {
    // Across x, out along z from 2 to 3: about y, its profile is read along
    // x and the mirror puts it back on z.
    const box = { type: 'box', min: { y: n(0), z: n(2) }, max: { y: n(1), z: n(3) } };
    const { node, details } = project({ kind: 'revolve', axis: 'y' }, 'x', box);
    const object = sweptObject(details, node)!;
    if (object.shape.type !== 'revolve') throw new Error('a revolve');
    expect(object.shape.profile.type === 'box' && object.shape.profile.min.x?.expression).toBe('2');
    const map = transform3(object.transform)!;
    const back = apply3(map, [2.5, 0.5, 0]);
    expect(back.map((c) => Math.round(c * 1e9) / 1e9)).toEqual([0, 0.5, 2.5]);
});

test('a revolve about its sheet’s own axis makes nothing', () => {
    const box = { type: 'box', min: { x: n(2), y: n(0) }, max: { x: n(3), y: n(1) } };
    const { node, details } = project({ kind: 'revolve', axis: 'z' }, 'z', box);
    expect(sweptObject(details, node)).toBe(null);
});
