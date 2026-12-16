import * as api from '$lib/generated/runtime/api';
import { ok } from '$lib/api/fetch';
import type { MesherInfo, SolverInfo } from '$lib/generated/runtime/models';
import { runtime } from './connection.svelte';

/** The solvers the job service runs and their meshers, as they describe themselves. */
const state = $state({ solvers: [] as SolverInfo[], meshers: [] as MesherInfo[], loaded: false });

export function solvers(): SolverInfo[] {
    return state.solvers;
}

export function meshers(): MesherInfo[] {
    return state.meshers;
}

/** The mesher with `id`, if the job service has one. */
export function mesherById(id: string | null | undefined): MesherInfo | undefined {
    return state.meshers.find((mesher) => mesher.id === id);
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
    const [solvers, meshers] = await Promise.all([api.solvers(), api.meshers()]);
    state.solvers = ok(solvers).data;
    state.meshers = ok(meshers).data;
    state.loaded = true;
});
