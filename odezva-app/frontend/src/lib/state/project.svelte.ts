import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type {
    Model,
    ModelIssue,
    ProjectChange,
    ProjectDetails,
    ProjectId
} from '$lib/generated/editor/models';
import { editor } from './connection.svelte';
import { forgetHistory } from './history.svelte';

type Identified = { id: number };

/** Replaces `updated` entries by id (appending new ones) and drops `deleted`. */
function apply<T extends Identified>(list: T[], updated: T[], deleted: number[]) {
    for (const entry of updated) {
        const index = list.findIndex((known) => known.id === entry.id);
        if (index >= 0) list[index] = entry;
        else list.push(entry);
    }
    for (const id of deleted) {
        const index = list.findIndex((known) => known.id === id);
        if (index >= 0) list.splice(index, 1);
    }
    list.sort((a, b) => a.id - b.id);
}

/** An issue with where it belongs: the model's or a setup's. */
/** A model issue, or a warning, which does not block runs. */
export type Issue = ModelIssue & { setup?: number; warning?: boolean };

/**
 * One open project as the GUI sees it: its definition (`details`), its last
 * built model and whether that is outdated. Kept current by the server's
 * events; refetched when events may have been missed.
 */
export class ProjectStore {
    details = $state<ProjectDetails | null>(null);
    model = $state<Model | null>(null);
    dirty = $state(false);
    error = $state<string | null>(null);

    /**
     * Every issue of the last built model, setup issues after the model's,
     * then its warnings.
     */
    issues = $derived.by((): Issue[] => {
        if (!this.model) return [];
        const general = this.model.issues.map((issue) => JSON.stringify(issue));
        // A setup's own model repeats the project's issues it still has.
        const own = (issue: ModelIssue) => !general.includes(JSON.stringify(issue));
        return [
            ...this.model.issues,
            ...this.model.setup_issues.flatMap((entry) =>
                [...entry.issues, ...(entry.model_issues ?? []).filter(own)].map((issue) => ({
                    ...issue,
                    setup: entry.setup
                }))
            ),
            ...(this.model.warnings ?? []).map((issue) => ({ ...issue, warning: true }))
        ];
    });

    private loading: Promise<void> | null = null;

    constructor(readonly id: ProjectId) {}

    /** Fetches everything; concurrent calls share one fetch. */
    load(): Promise<void> {
        this.loading ??= (async () => {
            try {
                const [details, model] = await Promise.all([
                    api.project(this.id).then(ok),
                    api.model(this.id).then(ok)
                ]);
                this.details = details.data;
                this.model = model.data.model ?? null;
                this.dirty = model.data.dirty;
                this.error = null;
            } catch (error) {
                this.error = error instanceof Error ? error.message : String(error);
            } finally {
                this.loading = null;
            }
        })();
        return this.loading;
    }

    /** Applies one change event of this project. */
    receive(change: ProjectChange) {
        const details = this.details;
        if (!details) return;
        // A gap in revisions means missed events.
        if (change.revision > details.revision + 1) {
            void this.load();
            return;
        }
        details.revision = change.revision;
        details.dirty = change.dirty;
        details.unsaved = change.unsaved;
        this.dirty = change.dirty;
        switch (change.type) {
            case 'Name':
                details.name = change.data.name;
                break;
            case 'Units':
                details.units = change.data.units;
                // Rewritten fields are not in the event.
                if (change.data.rescaled) void this.load();
                break;
            case 'FrequenciesOfInterest':
                details.frequencies_of_interest = change.data.frequencies_of_interest;
                break;
            case 'Parameters':
                apply(details.parameters, change.data.changes.updated, change.data.changes.deleted);
                // Fields of other entities that use the parameters were
                // re-evaluated too; the event does not carry them.
                void this.load();
                break;
            case 'Materials':
                apply(details.materials, change.data.updated, change.data.deleted);
                break;
            case 'Domain':
                details.domain = change.data.domain;
                break;
            case 'Geometry':
                apply(details.geometry, change.data.updated, change.data.deleted);
                break;
            case 'Groups':
                apply(details.groups, change.data.updated, change.data.deleted);
                break;
            case 'Elements':
                apply(details.elements, change.data.updated, change.data.deleted);
                break;
            case 'Signals':
                apply(details.signals, change.data.updated, change.data.deleted);
                break;
            case 'Excitations':
                apply(details.excitations, change.data.updated, change.data.deleted);
                break;
            case 'Outputs':
                apply(details.outputs, change.data.updated, change.data.deleted);
                break;
            case 'Setups':
                apply(details.setups, change.data.updated, change.data.deleted);
                break;
            case 'Model':
                this.model = change.data.model;
                details.model_revision = change.data.model.revision;
                break;
            case 'Opened':
            case 'Closed':
            case 'Saved':
                break;
        }
    }
}

const stores = new Map<ProjectId, ProjectStore>();

/** The store of an open project, created and loaded on first use. */
export function projectStore(id: ProjectId): ProjectStore {
    let store = stores.get(id);
    if (!store) {
        store = new ProjectStore(id);
        stores.set(id, store);
        void store.load();
    }
    return store;
}

editor.onResync(() => Promise.allSettled([...stores.values()].map((store) => store.load())));

editor.onNotification((notification) => {
    if (notification.type !== 'ProjectChange') return;
    const change = notification.data;
    if (change.type === 'Closed') {
        stores.delete(change.project_id);
        forgetHistory(change.project_id);
        return;
    }
    stores.get(change.project_id)?.receive(change);
});
