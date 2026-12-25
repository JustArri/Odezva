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
import { usesCopyIndices } from '$lib/copies';

type Identified = { id: number };

/**
 * `list` with `updated` entries replaced by id (new ones added) and
 * `deleted` dropped: a new array, so that whatever read the list sees
 * the change.
 */
function apply<T extends Identified>(list: T[], updated: T[], deleted: number[]): T[] {
    const gone = new Set([...deleted, ...updated.map((entry) => entry.id)]);
    return [...list.filter((known) => !gone.has(known.id)), ...updated].sort((a, b) => a.id - b.id);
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

    /** The newest revision an event brought, which a reload must reach. */
    private latest = 0;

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
            // Events that came during the fetch may be newer than it.
            if (!this.error && (this.details?.revision ?? 0) < this.latest) await this.load();
        })();
        return this.loading;
    }

    /** Fetches the masked arrays' copy states again. */
    private async refreshCells() {
        try {
            const cells = ok(await api.geometryCells(this.id)).data;
            if (this.details) this.details.cell_states = cells;
        } catch {
            // The next load brings them.
        }
    }

    /** Fetches the graded nodes' fields per copy again. */
    private async refreshCopies() {
        try {
            const copies = ok(await api.geometryCopies(this.id)).data;
            if (this.details) this.details.graded_copies = copies;
        } catch {
            // The next load brings them.
        }
    }

    /** Applies one change event of this project. */
    receive(change: ProjectChange) {
        const details = this.details;
        if (!details) return;
        this.latest = Math.max(this.latest, change.revision);
        // Older than the snapshot. One edit may send several events of the
        // same revision, and saving keeps it.
        if (change.revision < details.revision) return;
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
                details.parameters = apply(
                    details.parameters,
                    change.data.changes.updated,
                    change.data.changes.deleted
                );
                // Fields of other entities that use the parameters were
                // re-evaluated too; the event does not carry them.
                void this.load();
                break;
            case 'Materials':
                details.materials = apply(
                    details.materials,
                    change.data.updated,
                    change.data.deleted
                );
                break;
            case 'Domain':
                details.domain = change.data.domain;
                break;
            case 'Geometry':
                details.geometry = apply(
                    details.geometry,
                    change.data.updated,
                    change.data.deleted
                );
                // A copy node's change changes the copies of graded nodes in it.
                if (details.graded_copies?.length || change.data.updated.some(usesCopyIndices))
                    void this.refreshCopies();
                if (
                    details.cell_states?.length ||
                    change.data.updated.some((node) => node.kind === 'array' && node.cells)
                )
                    void this.refreshCells();
                break;
            case 'Elements':
                details.elements = apply(
                    details.elements,
                    change.data.updated,
                    change.data.deleted
                );
                break;
            case 'Signals':
                details.signals = apply(details.signals, change.data.updated, change.data.deleted);
                break;
            case 'Excitations':
                details.excitations = apply(
                    details.excitations,
                    change.data.updated,
                    change.data.deleted
                );
                break;
            case 'Outputs':
                details.outputs = apply(details.outputs, change.data.updated, change.data.deleted);
                break;
            case 'Setups':
                details.setups = apply(details.setups, change.data.updated, change.data.deleted);
                break;
            case 'Masks':
                details.masks = apply(details.masks, change.data.updated, change.data.deleted);
                void this.refreshCells();
                if (details.graded_copies?.length) void this.refreshCopies();
                break;
            case 'Tables':
                details.tables = apply(details.tables, change.data.updated, change.data.deleted);
                // The fields that read them were re-evaluated; the event
                // does not carry them.
                void this.load();
                break;
            case 'Sweeps':
                details.sweeps = apply(details.sweeps, change.data.updated, change.data.deleted);
                break;
            case 'Optimizations':
                details.optimizations = apply(
                    details.optimizations,
                    change.data.updated,
                    change.data.deleted
                );
                break;
            case 'PartModels':
                details.part_models = change.data.part_models;
                break;
            case 'Footprints':
                details.footprints = change.data.footprints;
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
