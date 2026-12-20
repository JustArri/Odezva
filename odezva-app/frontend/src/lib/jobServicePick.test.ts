import { expect, test } from 'bun:test';
import { leastBusy } from './jobServicePick';
import type { ServiceStatus } from '$lib/generated/runtime/models';

function service(
    name: string,
    running: number,
    queued: number,
    workers: number,
    load: number | null
) {
    const status: ServiceStatus = {
        name,
        version: '0',
        instance: name,
        workers,
        running,
        queued,
        machine: { cores: 8, load, memory_total: null, memory_available: null }
    };
    return { name, status };
}

const pick = (...candidates: { name: string; status: ServiceStatus | null }[]) =>
    leastBusy(candidates)?.name;

test('leastBusy: fewest jobs per worker slot wins', () => {
    expect(pick(service('a', 1, 1, 1, 0), service('b', 1, 0, 1, 7))).toBe('b');
    expect(pick(service('a', 2, 0, 4, 0), service('b', 1, 0, 1, 0))).toBe('a');
});

test('leastBusy: machine load breaks ties', () => {
    expect(pick(service('a', 0, 0, 1, 6), service('b', 0, 0, 1, 1))).toBe('b');
});

test('leastBusy: equal services keep the first listed', () => {
    expect(pick(service('a', 0, 0, 1, 2), service('b', 0, 0, 1, 2.2))).toBe('a');
    expect(pick(service('a', 0, 0, 1, null), service('b', 0, 0, 1, null))).toBe('a');
});

test('leastBusy: one with a known status beats one without', () => {
    expect(pick({ name: 'a', status: null }, service('b', 3, 0, 1, 8))).toBe('b');
    expect(pick(service('a', 3, 0, 1, 8), { name: 'b', status: null })).toBe('a');
});

test('leastBusy: no candidates, no pick', () => {
    expect(pick()).toBe(undefined);
});
