import type { ServiceStatus } from '$lib/generated/runtime/models';

/**
 * How busy a job service is, lower first: its jobs per worker slot, which
 * decide how soon a job starts, then its machine's load per core.
 */
export function busyness(status: ServiceStatus): [number, number] {
    const jobs = (status.running + status.queued) / Math.max(1, status.workers);
    const machine = status.machine.load != null ? status.machine.load / status.machine.cores : 0;
    return [jobs, machine];
}

/** Machine loads per core closer than this count as equal. */
const LOAD_MARGIN = 0.05;

/**
 * The least busy of `candidates`, the first listed among equals, so that
 * runs stay on one of identical machines. One whose status is not known
 * yet is taken only when no other is.
 */
export function leastBusy<T extends { status: ServiceStatus | null }>(
    candidates: T[]
): T | undefined {
    let best: T | undefined;
    for (const candidate of candidates) {
        if (!best || (!best.status && candidate.status)) {
            best = candidate;
            continue;
        }
        if (!candidate.status || !best.status) continue;
        const [a, b] = [busyness(candidate.status), busyness(best.status)];
        if (a[0] < b[0] || (a[0] === b[0] && a[1] < b[1] - LOAD_MARGIN)) best = candidate;
    }
    return best;
}
