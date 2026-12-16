import type { DiagnosticResultArray } from '$lib/generated/runtime/models';
import { errorMessage } from '$lib/api/fetch';
import { lengthScale } from '$lib/units';
import { meshSetup } from './jobs.svelte';
import type { ProjectStore } from './project.svelte';
import { ui } from './ui.svelte';

/**
 * The mesh a setup's mesher makes of a project's last built model, as
 * `convert` condenses it, while the model is up to date and the project's
 * view shows meshes. Call it while a component initializes.
 */
export function loadMesh<T>(
    project: () => ProjectStore,
    convert: (mesh: DiagnosticResultArray, metersPerUnit: number) => T
) {
    const store = $derived(project());
    const setting = $derived(ui.meshSetting(store.id));
    const setups = $derived(store.details?.setups ?? []);
    const setupId = $derived(
        setups.find((entry) => entry.id === setting.setup)?.id ?? setups[0]?.id ?? null
    );
    const state = $state({
        mesh: null as T | null,
        error: null as string | null,
        busy: false
    });

    $effect(() => {
        const revision = store.model?.revision;
        const setup = setupId;
        // Its settings decide the mesh too.
        void JSON.stringify(setups.find((entry) => entry.id === setup)?.setup);
        const units = store.details?.units.length;
        state.mesh = null;
        state.error = null;
        if (!setting.show || setup == null || revision == null || store.dirty || !units) return;
        const scale = lengthScale[units];
        let current = true;
        state.busy = true;
        meshSetup(store.id, setup)
            .then((answer) => {
                if (current) state.mesh = convert(answer, scale);
            })
            .catch((failure) => {
                if (current) state.error = errorMessage(failure);
            })
            .finally(() => {
                if (current) state.busy = false;
            });
        return () => {
            current = false;
        };
    });

    return {
        get setting() {
            return setting;
        },
        get setupId() {
            return setupId;
        },
        get mesh() {
            return state.mesh;
        },
        get error() {
            return state.error;
        },
        get busy() {
            return state.busy;
        },
        toggle() {
            ui.setMeshSetting(store.id, { ...setting, show: !setting.show });
        },
        pick(setup: number) {
            ui.setMeshSetting(store.id, { ...setting, setup });
        }
    };
}

export type MeshLoader<T> = ReturnType<typeof loadMesh<T>>;
