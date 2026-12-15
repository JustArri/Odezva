import * as api from '$lib/generated/api';
import { ApiError, errorMessage, ok } from '$lib/api/fetch';
import type {
    JobId,
    JobView,
    ModelIssue,
    Phase,
    Progress,
    ProjectId,
    RunRejected,
    SetupId
} from '$lib/generated/models';
import { onNotification, onResync } from './connection.svelte';
import { openProject } from './projects.svelte';

/** Every job the server keeps, newest first. */
const jobs = $state<JobView[]>([]);

export function allJobs(): JobView[] {
    return jobs;
}

export function projectJobs(project: ProjectId): JobView[] {
    return jobs.filter((job) => job.project === project);
}

/** Phases of a running job, in words. */
export const phaseLabels: Record<Phase, string> = {
    preparing: 'Preparing',
    meshing: 'Meshing',
    solving: 'Solving',
    post_processing: 'Post-processing'
};

export function isActive(job: JobView): boolean {
    return job.state.type === 'queued' || job.state.type === 'running';
}

export function activeJobs(): JobView[] {
    return jobs.filter(isActive);
}

/**
 * Whether the project changed since the job was submitted; `null` when the
 * project is not open. Follows edits live through the project's fingerprint.
 */
export function isOutdated(job: JobView): boolean | null {
    const project = openProject(job.project);
    return project ? project.fingerprint !== job.fingerprint : null;
}

async function refresh() {
    const { data } = ok(await api.listJobs());
    jobs.splice(0, jobs.length, ...data);
}

onResync(refresh);

function setProgress(id: JobId, progress: Progress) {
    const job = jobs.find((job) => job.id === id);
    if (job?.state.type === 'running') job.state.progress = progress;
}

onNotification((notification) => {
    switch (notification.type) {
        case 'JobProgress':
            setProgress(notification.data.job_id, notification.data.progress);
            break;
        case 'Job': {
            const job = notification.data;
            const index = jobs.findIndex((known) => known.id === job.id);
            if (index >= 0) jobs[index] = { ...jobs[index], ...job };
            else jobs.unshift({ ...job });
            break;
        }
        case 'JobDeleted': {
            const index = jobs.findIndex((known) => known.id === notification.data.job_id);
            if (index >= 0) jobs.splice(index, 1);
            break;
        }
    }
});

/** Why a run was refused: the server's message and the issues to fix. */
export class RunRefused extends Error {
    constructor(
        message: string,
        readonly issues: ModelIssue[]
    ) {
        super(message);
        this.name = 'RunRefused';
    }
}

/** Queues a run of a setup; throws `RunRefused` with the issues when it cannot run. */
export async function runSetup(project: ProjectId, setup: SetupId): Promise<JobView> {
    try {
        return ok(await api.runSetup(project, setup)).data;
    } catch (error) {
        if (error instanceof ApiError && error.status === 409 && error.body) {
            const body = error.body as RunRejected;
            throw new RunRefused(body.message, body.issues ?? []);
        }
        throw error;
    }
}

export async function cancelJob(id: JobId) {
    await api.cancelJob(id);
}

export async function rerunJob(id: JobId): Promise<JobView> {
    return ok(await api.rerunJob(id)).data;
}

export async function deleteJob(id: JobId) {
    await api.deleteJob(id);
}

export { errorMessage };

export function shortId(id: string): string {
    return id.slice(0, 8);
}
