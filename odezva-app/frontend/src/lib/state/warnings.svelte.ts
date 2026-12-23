// Warnings that the project's model does not carry, gathered for the Issues
// tab: the solvers' warnings in jobs' results, setups their solver cannot
// run as given, optimizations that cannot run as set, and dispersion tables
// fitted past their limit.
import { SvelteMap } from 'svelte/reactivity';
import * as runtime from '$lib/generated/runtime/api';
import * as editor from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { Job, ResultsArrayRef } from '$lib/generated/runtime/models';
import type { ProjectDetails } from '$lib/generated/editor/models';
import { firstBatch } from '$lib/optimizations';
import { solverById, solversLoaded } from './solvers.svelte';
import { groupWarnings, pointsOf } from '$lib/jobWarnings';

export type { AppWarning } from '$lib/jobWarnings';
import type { AppWarning } from '$lib/jobWarnings';

// Results indexes never change, so each is fetched once.
const indexes = new Map<string, Promise<ResultsArrayRef>>();

/** A finished job's results index, fetched once. */
export function resultsIndex(id: string): Promise<ResultsArrayRef> {
    let entry = indexes.get(id);
    if (!entry) {
        entry = runtime.results(id).then((response) => ok(response).data);
        indexes.set(id, entry);
        entry.catch(() => indexes.delete(id));
    }
    return entry;
}

const jobWarnings = new SvelteMap<string, string[]>();

/**
 * Fetches the warnings of jobs not yet seen, and of the points of those
 * that are sweeps or studies; `jobIssues` then lists them.
 */
export function loadJobWarnings(warned: Job[], jobs: Job[]): void {
    for (const job of warned.flatMap((job) => [job, ...pointsOf(job, jobs)])) {
        if (jobWarnings.has(job.id)) continue;
        jobWarnings.set(job.id, []);
        // A job without results, such as a study's own, keeps no warnings.
        resultsIndex(job.id)
            .then((index) => jobWarnings.set(job.id, index.warnings ?? []))
            .catch(() => {});
    }
}

/**
 * The jobs whose warnings show: each setup's newest finished job, and the
 * one opened in Results or Jobs.
 */
export function warnedJobs(jobs: Job[], opened: string | null): Job[] {
    const newest = new Map<number, Job>();
    for (const job of jobs) {
        if (job.part_of || job.state.type !== 'finished') continue;
        if (!newest.has(job.setup) || job.id === opened) newest.set(job.setup, job);
    }
    const shown = [...newest.values()];
    const extra = jobs.find((job) => job.id === opened && !shown.includes(job));
    return extra ? [...shown, extra] : shown;
}

/**
 * The loaded warnings of `warned` and of their points, each message once:
 * where it came from counted, linking to the newest job that gave it.
 */
export function jobIssues(project: string, warned: Job[], jobs: Job[]): AppWarning[] {
    return groupWarnings(project, warned, jobs, (id) => jobWarnings.get(id) ?? []);
}

/** Setups and optimizations that cannot run as given. */
export function settingIssues(project: string, details: ProjectDetails | null): AppWarning[] {
    if (!details) return [];
    const found: AppWarning[] = [];
    for (const setup of details.setups) {
        const where = `setup ‘${setup.name}’`;
        const href = `/projects/${project}/setups?id=${setup.id}`;
        const add = (message: string) => found.push({ where, message, href });
        const runner = solverById(setup.setup.solver);
        if (!runner) {
            if (solversLoaded())
                add(
                    `the job service has no solver ${setup.setup.solver}, so this setup cannot run and its settings cannot be checked`
                );
            continue;
        }
        if (setup.setup.simultaneous && !runner.capabilities.simultaneous)
            add(`${runner.name} does not solve excitations together`);
        for (const key of Object.keys(setup.setup.settings ?? {}))
            if (!runner.settings.some((spec) => spec.key === key))
                add(`setting ${key} is not taken by ${runner.name}`);
        for (const id of setup.setup.diagnostics ?? [])
            if (!runner.diagnostics?.some((spec) => spec.id === id))
                add(`diagnostic ${id} is not offered by ${runner.name}`);
    }
    for (const target of details.optimizations) {
        const where = `optimization ‘${target.name}’`;
        const href = `/projects/${project}/optimizations?id=${target.id}`;
        if ((target.masks ?? []).length && (target.algorithm ?? 'nelder_mead') !== 'genetic')
            found.push({
                where,
                message:
                    'its algorithm moves numbers and rounds cells to states; the genetic algorithm suits masks',
                href
            });
        const batch = firstBatch(target, details.masks);
        if (target.drive !== 'external' && (target.budget ?? 100) < batch)
            found.push({
                where,
                message: `the search's first batch takes ${batch} points: a budget below that cannot run`,
                href
            });
    }
    return found;
}

/** Whether a material response's warning is about a dispersion table's fit. */
export const isFitWarning = (message: string) => message.includes('dispersion table');

const fits = new SvelteMap<string, string[]>();

/**
 * Fits the project's dispersion tables at its revision, for `fitIssues`;
 * only the newest revision's are kept.
 */
export function loadFitWarnings(project: string, details: ProjectDetails | null): void {
    if (!details) return;
    const revision = details.revision;
    for (const material of details.materials) {
        const kind = material.kind as {
            dispersion_table?: unknown;
            magnetic_dispersion_table?: unknown;
        };
        if (!kind.dispersion_table && !kind.magnetic_dispersion_table) continue;
        const key = `${project}/${material.id}/${revision}`;
        if (fits.has(key)) continue;
        for (const old of fits.keys())
            if (old.startsWith(`${project}/${material.id}/`)) fits.delete(old);
        fits.set(key, []);
        editor
            .materialResponse(project, material.id)
            .then((result) => fits.set(key, ok(result).data.warnings.filter(isFitWarning)))
            .catch(() => fits.delete(key));
    }
}

/** Dispersion tables fitted past their limit, as issues. */
export function fitIssues(project: string, details: ProjectDetails | null): AppWarning[] {
    if (!details) return [];
    return details.materials.flatMap((material) =>
        (fits.get(`${project}/${material.id}/${details.revision}`) ?? []).map((message) => ({
            where: `material ‘${material.name}’`,
            message,
            href: `/projects/${project}/materials?id=${material.id}`
        }))
    );
}
