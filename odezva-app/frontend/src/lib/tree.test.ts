import { expect, test } from 'bun:test';
import type { NodeInfo, ProjectDetails } from '$lib/generated/editor/models';
import { isCollapsed, unfoldedTo } from './tree';

const node = (id: number, kind: string, parent: number | null) =>
    ({ id, kind, parent, name: `n${id}`, index: id, enabled: true }) as unknown as NodeInfo;

test('what a view picks, the tree unfolds to', () => {
    const geometry = [
        node(0, 'board', null),
        node(1, 'board_layer', 0),
        node(5, 'board_parts', 0),
        node(6, 'board_part', 5),
        node(9, 'group', null)
    ];
    const details = { geometry } as unknown as ProjectDetails;
    // A board's parts start closed; the user closed the board too.
    const open = unfoldedTo(details, new Set([0]), 6);
    for (const id of [0, 5, 6])
        expect(isCollapsed(open, geometry.find((n) => n.id === id)!)).toBe(false);
    // What holds nothing picked stays as it was.
    expect(isCollapsed(open, geometry[1])).toBe(true);
    expect(unfoldedTo(details, new Set([9]), 6).has(9)).toBe(true);
});
