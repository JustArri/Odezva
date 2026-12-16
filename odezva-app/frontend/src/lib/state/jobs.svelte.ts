import * as editorApi from '$lib/generated/editor/api';
import * as api from '$lib/generated/runtime/api';
import { ApiError, errorMessage, ok } from '$lib/api/fetch';
import type { ErrorBody, ModelIssue, ProjectId, SetupId } from '$lib/generated/editor/models';
import type {
    CombineBody,
    DiagnosticResultArray,
    Job,
    JobId,
    JobSpec,
    Phase,
    Progress
} from '$lib/generated/runtime/models';
import { runtime } from './connection.svelte';
import { openProject } from './projects.svelte';

/** Every job the job service keeps, newest first. */
const jobs = $state<Job[]>([]);

export function allJobs(): Job[] {
    return jobs;
}

export function projectJobs(project: ProjectId): Job[] {
    return jobs.filter((job) => job.project === project);
}

/** Phases of a running job, in words. */
export const phaseLabels: Record<Phase, string> = {
    preparing: 'Preparing',
    meshing: 'Meshing',
    solving: 'Solving',
    post_processing: 'Post-processing'
};

export function isActive(job: Job): boolean {
    return job.state.type === 'queued' || job.state.type === 'running';
}

export function activeJobs(): Job[] {
    return jobs.filter(isActive);
}

/**
 * Whether the project changed since the job was submitted; `null` when the
 * project is not open in the editor. Follows edits live through the project's fingerprint.
 */
export function isOutdated(job: Job): boolean | null {
    const project = job.project ? openProject(job.project) : undefined;
    return project ? project.fingerprint !== job.fingerprint : null;
}

async function refresh() {
    const { data } = ok(await api.listJobs());
    jobs.splice(0, jobs.length, ...data);
}

runtime.onResync(refresh);

function setProgress(id: JobId, progress: Progress) {
    const job = jobs.find((job) => job.id === id);
    if (job?.state.type === 'running') job.state.progress = progress;
}

runtime.onNotification((notification) => {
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

/**
 * Runs a setup: takes the project's spec from the editor and submits it to
 * the job service. Throws `RunRefused` with the issues when it cannot run.
 */
export async function runSetup(project: ProjectId, setup: SetupId): Promise<Job> {
    try {
        const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
        return ok(await api.submitJob(spec)).data;
    } catch (error) {
        if (error instanceof ApiError && error.code === 'not_runnable') {
            const body = error.body as ErrorBody;
            throw new RunRefused(body.message, body.issues ?? []);
        }
        throw error;
    }
}

/**
 * What the setup's solver would reject, without running it; `null` when the
 * editor refuses the spec (its own issues say why) or no solver takes it.
 */
export async function checkSetup(project: ProjectId, setup: SetupId): Promise<ModelIssue[] | null> {
    try {
        const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
        return ok(await api.checkJob(spec)).data;
    } catch (error) {
        if (error instanceof ApiError && ['not_runnable', 'no_solver'].includes(error.code ?? '')) {
            return null;
        }
        throw error;
    }
}

/** The mesh the setup's solver would run on, from its mesher, without running it. */
export async function meshSetup(
    project: ProjectId,
    setup: SetupId
): Promise<DiagnosticResultArray> {
    const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
    return ok(await api.meshJob(spec)).data;
}

export async function cancelJob(id: JobId) {
    await api.cancelJob(id);
}

export async function rerunJob(id: JobId): Promise<Job> {
    return ok(await api.rerunJob(id)).data;
}

/**
 * Queues a job combining the runs of a finished job. Throws `RunRefused`
 * with the issues when the drives cannot be combined.
 */
export async function combineJob(id: JobId, body: CombineBody): Promise<Job> {
    try {
        return ok(await api.combineJob(id, body)).data;
    } catch (error) {
        if (error instanceof ApiError && error.code === 'not_runnable') {
            const errorBody = error.body as ErrorBody;
            throw new RunRefused(errorBody.message, errorBody.issues ?? []);
        }
        throw error;
    }
}

export async function deleteJob(id: JobId) {
    await api.deleteJob(id);
}

export { errorMessage };

export function shortId(id: string): string {
    return id.slice(0, 8);
}
