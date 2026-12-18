import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { SavedProject } from '$lib/generated/editor/models';
import { editor } from './connection.svelte';

/** Projects saved on the server, by name. */
const saved = $state<SavedProject[]>([]);
/** The paths of the saved projects' folders, sorted. */
const folders = $state<string[]>([]);
const status = $state({ loaded: false, error: null as string | null });

export function savedProjects(): SavedProject[] {
    return saved;
}

export function savedFolders(): string[] {
    return folders;
}

export function savedStatus() {
    return status;
}

export async function refreshSaved() {
    try {
        const [projects, paths] = await Promise.all([
            api.listSavedProjects().then((response) => ok(response).data),
            api.listFolders().then((response) => ok(response).data)
        ]);
        saved.splice(0, saved.length, ...projects);
        folders.splice(0, folders.length, ...paths);
        status.error = null;
    } catch (error) {
        status.error = error instanceof Error ? error.message : String(error);
    }
    status.loaded = true;
}

editor.onResync(refreshSaved);

editor.onNotification((notification) => {
    // A save adds a file or changes its date.
    if (
        notification.type === 'SavedProjects' ||
        (notification.type === 'ProjectChange' && notification.data.type === 'Saved')
    ) {
        void refreshSaved();
    }
});
