import * as api from '$lib/generated/runtime/api';
import { ok } from '$lib/api/fetch';
import type { SolverInfo } from '$lib/generated/runtime/models';
import { runtime } from './connection.svelte';

/** The solvers the job service runs, as they describe themselves. */
const state = $state({ solvers: [] as SolverInfo[], loaded: false });

export function solvers(): SolverInfo[] {
    return state.solvers;
}

/** Whether the list has been fetched since the job service last connected. */
export function solversLoaded(): boolean {
    return state.loaded;
}

/** The solver with `id`, if the job service has one. */
export function solverById(id: string): SolverInfo | undefined {
    return state.solvers.find((solver) => solver.id === id);
}

/** A solver's name, or its id while the job service does not list it. */
export function solverName(id: string): string {
    return solverById(id)?.name ?? id;
}

runtime.onResync(async () => {
    state.solvers = ok(await api.solvers()).data;
    state.loaded = true;
});
