import * as api from '$lib/generated/runtime/api';
import { ok } from '$lib/api/fetch';
import { on } from '$lib/api/services';
import type { MesherInfo, SolverInfo } from '$lib/generated/runtime/models';
import { jobServices, onJobServiceRemoved, onJobServiceResync } from './jobServices.svelte';

/** What each job service runs, by its URL, as the solvers describe themselves. */
const hosted = $state<Record<string, { solvers: SolverInfo[]; meshers: MesherInfo[] }>>({});

/** Every solver of any job service, once each, in the services' order. */
export function solvers(): SolverInfo[] {
    return unique(jobServices().flatMap((service) => hosted[service.url]?.solvers ?? []));
}

export function meshers(): MesherInfo[] {
    return unique(jobServices().flatMap((service) => hosted[service.url]?.meshers ?? []));
}

function unique<T extends { id: string }>(items: T[]): T[] {
    const seen = new Set<string>();
    return items.filter((item) => !seen.has(item.id) && seen.add(item.id));
}

/** The URLs of the job services that host solver `id`. */
export function solverHosts(id: string): string[] {
    return jobServices()
        .filter((service) => hosted[service.url]?.solvers.some((solver) => solver.id === id))
        .map((service) => service.url);
}

export function hostsSolver(url: string, id: string): boolean {
    return hosted[url]?.solvers.some((solver) => solver.id === id) ?? false;
}

/** The mesher with `id`, if a job service has one. */
export function mesherById(id: string | null | undefined): MesherInfo | undefined {
    return meshers().find((mesher) => mesher.id === id);
}

/** Whether any job service's list has been fetched. */
export function solversLoaded(): boolean {
    return Object.keys(hosted).length > 0;
}

/** The solver with `id`, if a job service has one. */
export function solverById(id: string): SolverInfo | undefined {
    return solvers().find((solver) => solver.id === id);
}

/** A solver's name, or its id while no job service lists it. */
export function solverName(id: string): string {
    return solverById(id)?.name ?? id;
}

onJobServiceResync(async (service) => {
    const [solvers, meshers] = await Promise.all([
        api.solvers(on(service.url)),
        api.meshers(on(service.url))
    ]);
    hosted[service.url] = { solvers: ok(solvers).data, meshers: ok(meshers).data };
});

onJobServiceRemoved((service) => {
    delete hosted[service.url];
});
