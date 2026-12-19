import { expect, test } from 'bun:test';
import type { ProjectDetails } from '$lib/generated/editor/models';
import { bevelFaces, bevelSources, newBevel } from './booleanBevels';
import type { BooleanInfo } from './nodes';

const box = { type: 'box', min: {}, max: {} };
const rod = { type: 'cylinder', start: {}, end: {}, radius: {} };

const details = {
    geometry: [
        { id: 1, kind: 'boolean', name: 'board', parent: null, bevels: [] },
        { id: 2, kind: 'object', name: 'plate', parent: 1, shape: box },
        { id: 3, kind: 'array', name: 'holes', parent: 1 },
        { id: 4, kind: 'object', name: 'via', parent: 3, shape: rod },
        { id: 5, kind: 'object', name: 'outside', parent: null, shape: box }
    ]
} as unknown as ProjectDetails;
const board = details.geometry[0] as BooleanInfo;

test('bevels offer the faces of the objects below, by path', () => {
    const faces = bevelFaces(details, board);
    expect(faces.includes('plate.z_max')).toBe(true);
    expect(faces.includes('holes/via.side')).toBe(true);
    expect(faces.includes('holes/via.inner')).toBe(false);
    expect(faces.some((face) => face.startsWith('outside'))).toBe(false);
});

test('a new bevel starts between two operands', () => {
    const bevel = newBevel(bevelFaces(details, board), '0.2');
    expect(bevel.between).toEqual(['plate.x_min', 'holes/via.side']);
    expect(bevel.fillet).toBe('0.2');
});

test('bevels edit as sources', () => {
    const sources = bevelSources([
        {
            between: ['a.x_max', 'b.side'],
            chamfer: { expression: 'w/2', value: { kind: 'unevaluated' } }
        }
    ] as never);
    expect(sources).toEqual([{ between: ['a.x_max', 'b.side'], chamfer: 'w/2' }]);
});
