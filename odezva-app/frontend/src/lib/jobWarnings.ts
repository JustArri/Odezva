import type { Job } from '$lib/generated/runtime/models';

/** A warning found outside the model, with where it is seen or mended. */
export interface AppWarning {
    /** “job 1a2b3c (fine mesh)”, “setup ‘fine mesh’”, … */
    where: string;
    message: string;
    href: string;
}

const shortId = (id: string) => id.slice(0, 8);

/** The most points of a sweep or study whose warnings are read. */
export const POINTS = 100;

/** A finished group job's newest points, at most `POINTS` of them. */
export function pointsOf(group: Job, jobs: Job[]): Job[] {
    return jobs
        .filter((job) => job.part_of === group.id && job.state.type === 'finished')
        .slice(0, POINTS);
}

/**
 * The warnings of `warned` and of their points, each message once: where
 * it came from counted, linking to the newest job that gave it.
 */
export function groupWarnings(
    project: string,
    warned: Job[],
    jobs: Job[],
    warningsOf: (id: string) => string[]
): AppWarning[] {
    const found = new Map<string, { jobs: Job[]; groups: Map<string, number> }>();
    const note = (job: Job, group?: Job) => {
        for (const message of warningsOf(job.id)) {
            let entry = found.get(message);
            if (!entry) found.set(message, (entry = { jobs: [], groups: new Map() }));
            if (entry.jobs.includes(job)) continue;
            entry.jobs.push(job);
            if (group) entry.groups.set(group.id, (entry.groups.get(group.id) ?? 0) + 1);
        }
    };
    for (const job of warned) {
        note(job);
        for (const point of pointsOf(job, jobs)) note(point, job);
    }
    return [...found].map(([message, { jobs: from, groups }]) => {
        const first = from[0];
        const group = groups.size === 1 ? jobs.find((job) => groups.has(job.id)) : undefined;
        const points = group ? pointsOf(group, jobs).length : 0;
        const where =
            from.length === 1 && !group
                ? `job ${shortId(first.id)} (${first.setup_name})`
                : group && groups.get(group.id) === from.length
                  ? `${from.length} of ${points}${points === POINTS ? ' newest' : ''} points of job ${shortId(group.id)} (${group.setup_name})`
                  : `${from.length} jobs (${[...new Set(from.map((job) => job.setup_name))].join(', ')})`;
        return { where, message, href: `/projects/${project}/results?job=${first.id}` };
    });
}
