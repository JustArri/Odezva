import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { SavedProject } from '$lib/generated/editor/models';
import { editor } from './connection.svelte';

/** Projects saved on the server, by name. */
const saved = $state<SavedProject[]>([]);
const status = $state({ loaded: false, error: null as string | null });

export function savedProjects(): SavedProject[] {
    return saved;
}

export function savedStatus() {
    return status;
}

export async function refreshSaved() {
    try {
        const { data } = ok(await api.listSavedProjects());
        saved.splice(0, saved.length, ...data);
        status.error = null;
    } catch (error) {
        status.error = error instanceof Error ? error.message : String(error);
    }
    status.loaded = true;
}

editor.onResync(refreshSaved);

editor.onNotification((notification) => {
    // A first save adds a file.
    if (notification.type === 'ProjectChange' && notification.data.type === 'Saved') {
        void refreshSaved();
    }
});
