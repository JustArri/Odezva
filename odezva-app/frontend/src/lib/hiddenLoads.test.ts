import { expect, test } from 'bun:test';
import type { ProjectDetails } from '$lib/generated/editor/models';
import { withoutHidden } from './hiddenLoads';

const details = {
    id: 'p',
    geometry: [
        { id: 0, kind: 'board', parent: null },
        { id: 5, kind: 'board_parts', parent: 0 },
        { id: 6, kind: 'board_part', parent: 5 }
    ],
    elements: [
        { id: 1, name: 'R1', parent: 6 },
        { id: 2, name: 'free', parent: null },
        { id: 3, name: 'off', parent: null, enabled: false }
    ],
    excitations: [{ id: 1, name: 'p1', parent: 0 }],
    outputs: [{ id: 1, name: 'o', parent: 6 }]
} as unknown as ProjectDetails;

test('hiding a node hides the loads in it and under it', () => {
    const names = (d: ProjectDetails) => d.elements.map((e) => e.name);
    expect(names(withoutHidden(details, [], []))).toEqual(['R1', 'free']);
    // Hiding the parts hides a part's element, not the board's port.
    const parts = withoutHidden(details, [], [5], true);
    expect(names(parts)).toEqual(['free']);
    expect(parts.excitations.length).toBe(1);
    expect(parts.outputs.length).toBe(0);
    expect(withoutHidden(details, [], [0]).excitations.length).toBe(0);
    expect(names(withoutHidden(details, ['elements/2'], []))).toEqual(['R1']);
});
