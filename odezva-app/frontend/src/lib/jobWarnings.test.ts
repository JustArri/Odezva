import { expect, test } from 'bun:test';
import type { Job } from '$lib/generated/runtime/models';
import { groupWarnings, POINTS } from './jobWarnings';

const job = (id: string, setup: number, part_of?: string): Job =>
    ({
        id,
        setup,
        setup_name: `setup ${setup}`,
        part_of,
        state: { type: 'finished' }
    }) as unknown as Job;

const narrow = 'port 3: up to 1 % of its power lies in the outer tenth';

test('a message from several setups is listed once, counting its jobs', () => {
    const jobs = [job('aaaaaaaa1', 1), job('bbbbbbbb2', 2), job('cccccccc3', 3)];
    const listed = groupWarnings('p', jobs, jobs, (id) =>
        id === 'bbbbbbbb2' ? [narrow] : [narrow, 'other']
    );
    expect(listed).toEqual([
        {
            where: '3 jobs (setup 1, setup 2, setup 3)',
            message: narrow,
            href: '/projects/p/results?job=aaaaaaaa1'
        },
        {
            where: '2 jobs (setup 1, setup 3)',
            message: 'other',
            href: '/projects/p/results?job=aaaaaaaa1'
        }
    ]);
});

test("a study's points are counted against its points, not listed each", () => {
    const study = job('study000', 1);
    const points = Array.from({ length: 120 }, (_, i) => job(`point${i}`, 1, study.id));
    const listed = groupWarnings('p', [study], [study, ...points], (id) =>
        id.startsWith('point') && Number(id.slice(5)) % 3 === 0 ? [narrow] : []
    );
    const warned = points.slice(0, POINTS).filter((_, i) => i % 3 === 0).length;
    expect(listed).toEqual([
        {
            where: `${warned} of ${POINTS} newest points of job study000 (setup 1)`,
            message: narrow,
            href: '/projects/p/results?job=point0'
        }
    ]);
});

test('one job keeps its own name', () => {
    const only = job('dddddddd4', 4);
    expect(groupWarnings('p', [only], [only], () => [narrow])[0].where).toBe(
        'job dddddddd (setup 4)'
    );
});
