import { SvelteSet } from 'svelte/reactivity';
import * as editorApi from '$lib/generated/editor/api';
import * as api from '$lib/generated/runtime/api';
import { ApiError, errorMessage, ok } from '$lib/api/fetch';
import type {
    ErrorBody,
    ModelIssue,
    ProjectId,
    OptimizationId,
    SetupId,
    SweepId
} from '$lib/generated/editor/models';
import type {
    AdaptSettings,
    Adaptation,
    CombineBody,
    DiagnosticResultArray,
    Job,
    JobId,
    JobSpec,
    Phase,
    PointSplit,
    QueuePlace,
    QueueWait,
    Progress,
    SplitBy,
    Study,
    StudySpec,
    SweepSpec
} from '$lib/generated/runtime/models';
import { forgetJob, jobHome, on, setJobHome } from '$lib/api/services';
import {
    jobService,
    onJobServiceNotification,
    onJobServiceRemoved,
    onJobServiceResync,
    pickJobService,
    serviceLabel
} from './jobServices.svelte';
import { openProject } from './projects.svelte';
import { hostsSolver } from './solvers.svelte';

/** Every job the job services keep, newest first. */
const jobs = $state<Job[]>([]);

/** The URL of the job service a job runs on. */
export function jobServiceOf(job: Job): string | undefined {
    return jobHome(job.id);
}

export function allJobs(): Job[] {
    return jobs;
}

export function projectJobs(project: ProjectId): Job[] {
    return jobs.filter((job) => job.project === project);
}

/**
 * `list` with the parts of each split job right after it, in their order;
 * a part whose split job is not listed stays where it is.
 */
export function nestParts(list: Job[]): Job[] {
    const listed = new Set(list.map((job) => job.id));
    const byId = new Map(list.map((job) => [job.id, job]));
    const nested: Job[] = [];
    for (const job of list) {
        if (job.part_of && listed.has(job.part_of)) continue;
        nested.push(job);
        for (const part of job.parts ?? []) {
            const found = byId.get(part.job);
            if (found) nested.push(found);
        }
    }
    return nested;
}

/** Group jobs whose parts are listed, in every list; the others are collapsed. */
export const expandedJobs = new SvelteSet<JobId>();

/** `nested` (from `nestParts`) without the parts of collapsed jobs, but for
 * `keep`, such as the selected one. */
export function shownJobs(nested: Job[], keep?: string | null): Job[] {
    const listed = new Set(nested.map((job) => job.id));
    return nested.filter(
        (job) =>
            !job.part_of ||
            !listed.has(job.part_of) ||
            expandedJobs.has(job.part_of) ||
            job.id === keep
    );
}

/**
 * What each part of a group job is, by its id: in an optimization run a
 * point (in the order they were asked for) or the verification of one,
 * which runs another setup with the same values; in a sweep a numbered
 * point; elsewhere a numbered part.
 */
export function partLabels(list: Job[]): Map<JobId, string> {
    const byId = new Map(list.map((job) => [job.id, job]));
    const labels = new Map<JobId, string>();
    for (const job of list) {
        if (!job.parts?.length) continue;
        const points = new Map<string, number>();
        let count = 0;
        job.parts.forEach((part, index) => {
            if (!job.study) {
                labels.set(
                    part.job,
                    `${job.adapt ? 'Pass' : part.values ? 'Point' : 'Part'} ${index + 1}`
                );
                return;
            }
            const key = JSON.stringify(part.values ?? []);
            if (byId.get(part.job)?.setup === job.setup || !points.has(key)) {
                count += 1;
                points.set(key, count);
                labels.set(part.job, `Point ${count}`);
            } else labels.set(part.job, `Verification of point ${points.get(key)}`);
        });
    }
    return labels;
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

function newestFirst(a: Job, b: Job): number {
    return b.submitted_at.localeCompare(a.submitted_at);
}

/** Replaces the jobs of the service at `url` with `fresh`. */
function replaceJobs(url: string, fresh: Job[]) {
    const kept = jobs.filter((job) => jobHome(job.id) !== url);
    for (const job of fresh) setJobHome(job.id, url);
    jobs.splice(0, jobs.length, ...[...kept, ...fresh].sort(newestFirst));
}

onJobServiceResync(async (service) => {
    replaceJobs(service.url, ok(await api.listJobs(undefined, on(service.url))).data);
});

onJobServiceRemoved((service) => {
    for (const job of jobs.filter((job) => jobHome(job.id) === service.url)) forgetJob(job.id);
    replaceJobs(service.url, []);
});

function setProgress(id: JobId, progress: Progress) {
    const job = jobs.find((job) => job.id === id);
    if (job?.state.type === 'running') job.state.progress = progress;
}

onJobServiceNotification((service, notification) => {
    switch (notification.type) {
        case 'JobProgress':
            setProgress(notification.data.job_id, notification.data.progress);
            break;
        case 'Job': {
            const job = notification.data;
            setJobHome(job.id, service.url);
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

/** The solver a spec's setup names. */
function specSolver(spec: JobSpec): string | undefined {
    const setups = (
        spec.project as unknown as { setups?: Record<string, { setup?: { solver?: string } }> }
    ).setups;
    return setups?.[String(spec.setup)]?.setup?.solver;
}

/**
 * The job service to send `spec` to: `chosen`, else the least busy of the
 * connected ones that host its solver.
 */
function target(spec: JobSpec, chosen?: string): string {
    if (chosen) return chosen;
    const solver = specSolver(spec);
    const picked = pickJobService((url) => solver != null && hostsSolver(url, solver));
    if (!picked) {
        throw new Error(
            solver ? `No connected job service runs '${solver}'` : 'The setup names no solver'
        );
    }
    return picked.url;
}

/**
 * Runs a setup: takes the project's spec from the editor and submits it to
 * `service`, or to the least busy job service that hosts its solver, at
 * `priority` in its queue.
 * Throws `RunRefused` with the issues when it cannot run.
 */
export async function runSetup(
    project: ProjectId,
    setup: SetupId,
    service?: string,
    priority = 0
): Promise<Job> {
    try {
        const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
        if (priority) spec.priority = priority;
        const url = target(spec, service);
        const job = ok(await api.submitJob(spec, on(url))).data;
        setJobHome(job.id, url);
        return job;
    } catch (error) {
        if (error instanceof ApiError && error.code === 'not_runnable') {
            const body = error.body as ErrorBody;
            throw new RunRefused(body.message, body.issues ?? []);
        }
        throw error;
    }
}

/**
 * Runs a sweep: takes its spec from the editor and submits it to the least
 * busy job service that hosts its solver, whose workers run the points; or,
 * with `services`, spreads the points over theirs. With `split`, each
 * point is a split job whose parts go to those workers. Throws `RunRefused`
 * with the issues when the setup cannot run.
 */
export async function runSweep(
    project: ProjectId,
    sweep: SweepId,
    services: string[] = [],
    split?: PointSplit
): Promise<Job> {
    try {
        const spec = ok(await editorApi.sweepSpec(project, sweep)).data as SweepSpec;
        const home =
            services.length > 0
                ? (pickJobService((url) => services.includes(url))?.url ?? services[0])
                : target(spec.spec as JobSpec);
        const addresses = services.map((url) =>
            url === home ? 'here' : new URL(url, window.location.href).origin
        );
        const job = ok(
            await api.sweepJob({ sweep: spec, services: addresses, split }, on(home))
        ).data;
        setJobHome(job.id, home);
        return job;
    } catch (error) {
        if (error instanceof ApiError && error.code === 'not_runnable') {
            const body = error.body as ErrorBody;
            throw new RunRefused(body.message, body.issues ?? []);
        }
        throw error;
    }
}

/**
 * Runs an optimization: takes its study spec from the editor and starts the
 * study on the least busy job service that hosts its solver, whose workers
 * run the points; or, with `services`, spreads them over theirs. Throws
 * `RunRefused` with the issues when the setup cannot run.
 */
export async function runOptimization(
    project: ProjectId,
    optimization: OptimizationId,
    services: string[] = []
): Promise<Job> {
    try {
        const spec = ok(await editorApi.studySpec(project, optimization)).data as StudySpec;
        const home =
            services.length > 0
                ? (pickJobService((url) => services.includes(url))?.url ?? services[0])
                : target(spec.spec as JobSpec);
        const addresses = services.map((url) =>
            url === home ? 'here' : new URL(url, window.location.href).origin
        );
        const job = ok(await api.startStudy({ study: spec, services: addresses }, on(home))).data;
        setJobHome(job.id, home);
        return job;
    } catch (error) {
        if (error instanceof ApiError && error.code === 'not_runnable') {
            const body = error.body as ErrorBody;
            throw new RunRefused(body.message, body.issues ?? []);
        }
        throw error;
    }
}

/**
 * Runs adaptive mesh passes of a setup on the least busy job service that
 * hosts its solver. Throws `RunRefused` with the issues when the setup
 * cannot run.
 */
export async function runMeshPasses(
    project: ProjectId,
    setup: SetupId,
    settings: AdaptSettings
): Promise<Job> {
    try {
        const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
        const url = target(spec);
        const job = ok(await api.adaptJob({ spec, settings }, on(url))).data;
        setJobHome(job.id, url);
        return job;
    } catch (error) {
        if (error instanceof ApiError && error.code === 'not_runnable') {
            const body = error.body as ErrorBody;
            throw new RunRefused(body.message, body.issues ?? []);
        }
        throw error;
    }
}

/** Adaptive mesh passes' record, from their job's service. */
export async function adaptationRecord(job: JobId): Promise<Adaptation> {
    return ok(await api.adaptation(job)).data;
}

/** A study's record, from its job's service. */
export async function studyRecord(job: JobId): Promise<Study> {
    return ok(await api.study(job)).data;
}

/**
 * Runs the batch an assisted study proposes, as `points` change it, or as
 * proposed.
 */
export async function approveBatch(job: JobId, points?: Study['proposal']): Promise<Study> {
    return ok(await api.approve(job, points ? { points } : {})).data;
}

/** Takes no more points into a study. */
export async function closeStudy(job: JobId): Promise<Study> {
    return ok(await api.closeStudy(job)).data;
}

/** Continues a cancelled study on the job services it ran on. */
export async function continueStudy(job: JobId): Promise<Job> {
    return ok(await api.continueStudy(job, { services: [] })).data;
}

/**
 * Runs a setup as a split job: its excitations, or `by` band its frequency
 * points, divided into parts that the workers of `services` run at once,
 * joined on the least busy of them. The services call each other at the
 * addresses the GUI knows them by.
 */
export async function splitSetup(
    project: ProjectId,
    setup: SetupId,
    services: string[],
    by: SplitBy = 'runs',
    priority = 0
): Promise<Job> {
    try {
        const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
        // Its parts take it from the spec.
        if (priority) spec.priority = priority;
        const home = pickJobService((url) => services.includes(url))?.url ?? services[0];
        if (!home) throw new Error('No connected job service runs the setup');
        const addresses = services.map((url) =>
            url === home ? 'here' : new URL(url, window.location.href).origin
        );
        const job = ok(await api.splitJob({ spec, services: addresses, by }, on(home))).data;
        setJobHome(job.id, home);
        return job;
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
        const solver = specSolver(spec);
        const host = pickJobService((url) => solver != null && hostsSolver(url, solver));
        if (!host) return null;
        return ok(await api.checkJob(spec, on(host.url))).data;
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
    // The same spec meshes the same: showing it again, or an edit undone,
    // takes the mesh made before.
    const key = `${target(spec)}\n${JSON.stringify(spec)}`;
    let mesh = meshes.get(key);
    if (!mesh) {
        mesh = api.meshJob(spec, on(target(spec))).then((answer) => ok(answer).data);
        meshes.set(key, mesh);
        mesh.catch(() => meshes.delete(key));
        while (meshes.size > MESHES_KEPT) meshes.delete(meshes.keys().next().value!);
    }
    return mesh;
}

/** The meshes made last, by the spec and service they came from. */
const meshes = new Map<string, Promise<DiagnosticResultArray>>();
const MESHES_KEPT = 4;

/** The modes of the setup's waveguide ports, as its solver would solve them, without running. */
export async function portModesSetup(
    project: ProjectId,
    setup: SetupId
): Promise<DiagnosticResultArray> {
    const spec = ok(await editorApi.jobSpec(project, setup)).data as JobSpec;
    return ok(await api.portModes(spec, on(target(spec)))).data;
}

export async function cancelJob(id: JobId) {
    await api.cancelJob(id);
}

/** Sets a job's priority: a queued one moves in its service's queue. */
export async function setJobPriority(id: JobId, priority: number): Promise<Job> {
    return ok(await api.setPriority(id, { priority })).data;
}

/** What a queued job waits for, as a phrase after "waiting for". */
export const queueWaitLabels: Record<QueueWait, string> = {
    worker: 'a free worker',
    gpu: 'the GPU',
    cores: 'CPU cores',
    memory: 'free memory'
};

/** 1st, 2nd, 3rd, 4th, …, 11th, 12th, 13th, 21st. */
export function ordinal(n: number): string {
    const teen = n % 100 >= 11 && n % 100 <= 13;
    const suffix = teen ? 'th' : ({ 1: 'st', 2: 'nd', 3: 'rd' }[n % 10] ?? 'th');
    return `${n}${suffix}`;
}

/** A queued job's place, "2nd in the queue, waiting for the GPU", or null. */
export function queueText(queue: QueuePlace | null | undefined): string | null {
    if (!queue) return null;
    const place = `${ordinal(queue.position)} in the queue`;
    return queue.waiting_for
        ? `${place}, waiting for ${queueWaitLabels[queue.waiting_for]}`
        : place;
}

/** Runs a job's snapshot again, on the job service that has it. */
export async function rerunJob(id: JobId): Promise<Job> {
    const job = ok(await api.rerunJob(id)).data;
    const home = jobHome(id);
    if (home) setJobHome(job.id, home);
    return job;
}

/**
 * Queues a job combining the runs of a finished job. Throws `RunRefused`
 * with the issues when the drives cannot be combined.
 */
export async function combineJob(id: JobId, body: CombineBody): Promise<Job> {
    try {
        const job = ok(await api.combineJob(id, body)).data;
        const home = jobHome(id);
        if (home) setJobHome(job.id, home);
        return job;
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

/** The name of the job service a job runs on, for people. */
export function jobServiceName(job: Job): string {
    const url = jobHome(job.id);
    return url ? serviceLabel(url) : 'unknown job service';
}

export { jobService };

export function shortId(id: string): string {
    return id.slice(0, 8);
}
