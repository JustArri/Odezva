import { expect, test } from 'bun:test';
import type { ProjectDetails, SolverSetupString } from '$lib/generated/editor/models';
import {
    leavingOutExcitation,
    leftOutByGroup,
    leftOutSummary,
    setupsLeavingOut,
    withLeftOut
} from './leaveOut';

test('lists stay sorted and empty ones go', () => {
    const one = withLeftOut(undefined, 'objects', 4, true);
    expect(one).toEqual({ objects: [4] });
    expect(withLeftOut(one, 'objects', 1, true)).toEqual({ objects: [1, 4] });
    expect(withLeftOut(one, 'objects', 4, true)).toEqual({ objects: [4] });
    expect(withLeftOut({ objects: [4], outputs: [2] }, 'objects', 4, false)).toEqual({
        outputs: [2]
    });
    expect(withLeftOut(one, 'objects', 4, false)).toBeUndefined();
});

test('the summary counts each list', () => {
    expect(leftOutSummary({ objects: [1, 2], outputs: [0] })).toBe('2 objects, 1 output');
    expect(leftOutSummary(undefined)).toBe('');
});

test('leaving out an excitation stops running and driving it', () => {
    const setup: SolverSetupString = {
        solver: 'fdtd_1d',
        settings: {},
        excitations: [0, 1],
        simultaneous: {
            drives: [
                { excitation: 0, mode: 0 },
                { excitation: 1, mode: 0 }
            ]
        }
    };
    const next = leavingOutExcitation(setup, 1);
    expect(next.disabled).toEqual({ excitations: [1] });
    expect(next.excitations).toEqual([0]);
    expect(next.simultaneous?.drives).toEqual([{ excitation: 0, mode: 0 }]);
});

test('a left-out group takes what is inside it along', () => {
    const details = {
        groups: [
            { id: 0, name: 'outer', parent: null },
            { id: 1, name: 'inner', parent: 0 }
        ],
        geometry: [],
        setups: [
            { id: 0, name: 'without outer', setup: { solver: 'x', disabled: { groups: [0] } } },
            { id: 1, name: 'without 3', setup: { solver: 'x', disabled: { objects: [3] } } }
        ]
    } as unknown as ProjectDetails;
    expect(leftOutByGroup(details, { groups: [0] }, 1)).toBe(true);
    expect(leftOutByGroup(details, { groups: [1] }, 0)).toBe(false);
    expect(leftOutByGroup(details, { groups: [0] }, null)).toBe(false);
    expect(setupsLeavingOut(details, 'objects', 3, 1)).toEqual(['without outer', 'without 3']);
    expect(setupsLeavingOut(details, 'objects', 2, null)).toEqual([]);
});
