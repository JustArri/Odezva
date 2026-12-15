import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { ProjectId, ProjectSummary } from '$lib/generated/editor/models';
import { editor } from './connection.svelte';

/** The projects open on the server, in the order they were opened. */
const open = $state<ProjectSummary[]>([]);
const status = $state({ loaded: false });

export function openProjects(): ProjectSummary[] {
    return open;
}

/** Whether the list has been fetched at least once. */
export function projectsLoaded(): boolean {
    return status.loaded;
}

export function openProject(id: ProjectId): ProjectSummary | undefined {
    return open.find((project) => project.id === id);
}

async function refresh() {
    const { data } = ok(await api.listProjects());
    open.splice(0, open.length, ...data);
    status.loaded = true;
}

editor.onResync(refresh);

editor.onNotification((notification) => {
    if (notification.type !== 'ProjectChange') return;
    const change = notification.data;
    const index = open.findIndex((project) => project.id === change.project_id);
    switch (change.type) {
        case 'Opened':
            if (index < 0) open.push(change.data.project);
            return;
        case 'Closed':
            if (index >= 0) open.splice(index, 1);
            return;
    }
    if (index < 0) {
        // A change of a project not known yet: events were missed.
        void refresh();
        return;
    }
    const project = open[index];
    project.revision = change.revision;
    project.dirty = change.dirty;
    project.unsaved = change.unsaved;
    project.fingerprint = change.fingerprint;
    if (change.type === 'Name') project.name = change.data.name;
    if (change.type === 'Model') project.model_revision = change.data.model.revision;
});
