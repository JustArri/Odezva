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
    const one = withLeftOut(undefined, 'geometry', 4, true);
    expect(one).toEqual({ geometry: [4] });
    expect(withLeftOut(one, 'geometry', 1, true)).toEqual({ geometry: [1, 4] });
    expect(withLeftOut(one, 'geometry', 4, true)).toEqual({ geometry: [4] });
    expect(withLeftOut({ geometry: [4], outputs: [2] }, 'geometry', 4, false)).toEqual({
        outputs: [2]
    });
    expect(withLeftOut(one, 'geometry', 4, false)).toBeUndefined();
});

test('the summary counts each list', () => {
    expect(leftOutSummary({ geometry: [1, 2], outputs: [0] })).toBe('2 geometry nodes, 1 output');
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

test('a left-out group or boolean takes what is inside it along', () => {
    const details = {
        geometry: [
            { id: 0, kind: 'group', name: 'outer', parent: null },
            { id: 1, kind: 'boolean', name: 'inner', parent: 0 }
        ],
        setups: [
            { id: 0, name: 'without outer', setup: { solver: 'x', disabled: { geometry: [0] } } },
            { id: 1, name: 'without 3', setup: { solver: 'x', disabled: { geometry: [3] } } }
        ]
    } as unknown as ProjectDetails;
    expect(leftOutByGroup(details, { geometry: [0] }, 1)).toBe(true);
    expect(leftOutByGroup(details, { geometry: [1] }, 0)).toBe(false);
    expect(leftOutByGroup(details, { geometry: [0] }, null)).toBe(false);
    expect(setupsLeavingOut(details, 3, 1)).toEqual(['without outer', 'without 3']);
    expect(setupsLeavingOut(details, 2, null)).toEqual([]);
});
