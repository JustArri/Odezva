<script lang="ts">
    import Help from './Help.svelte';
    import * as api from '$lib/generated/runtime/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { FieldData } from '$lib/generated/editor/models';
    import type { OutputResultArrayRef, ResultsArrayRef } from '$lib/generated/runtime/models';
    import { terminalLabel } from '$lib/excitations';
    import { fieldData, type Recorded } from '$lib/fieldImport';
    import { loadArray } from '$lib/results';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { projectJobs, shortId } from '$lib/state/jobs.svelte';
    import { formatDateTime } from '$lib/time.svelte';

    let {
        store,
        z,
        commit
    }: {
        store: ProjectStore;
        /** The plane's z in the project's length unit, when known: probes there are preferred. */
        z: number | null;
        commit: (data: FieldData) => Promise<unknown>;
    } = $props();

    const finished = $derived(projectJobs(store.id).filter((job) => job.state.type === 'finished'));
    let jobId = $state('');
    let results = $state.raw<ResultsArrayRef | null>(null);
    let error = $state<string | null>(null);
    let busy = $state(false);

    const slots = ['Ex', 'Ey', 'Hx', 'Hy'] as const;
    type Slot = (typeof slots)[number];
    /** Per slot, the index of the chosen result among `signals`, or -1 for none. */
    let chosen = $state<Record<Slot, number>>({ Ex: -1, Ey: -1, Hx: -1, Hy: -1 });

    /** The job's probe time signals. */
    const signals = $derived(
        (results?.outputs ?? []).filter(
            (entry): entry is OutputResultArrayRef => entry.data.type === 'time_signal'
        )
    );

    function label(entry: OutputResultArrayRef): string {
        const run = entry.terminal ? terminalLabel(store.details, entry.terminal) : '';
        return run ? `${entry.name} · ${run}` : entry.name;
    }

    /** The slot a probe of the project fills, by its field and component, and whether it is at the plane. */
    function slotOf(entry: OutputResultArrayRef): { slot: Slot; here: boolean } | null {
        const output = store.details?.outputs.find((output) => output.id === entry.output);
        if (output?.kind.type !== 'field_probe') return null;
        const name = `${output.kind.field.toUpperCase()}${output.kind.component}`;
        if (!(slots as readonly string[]).includes(name)) return null;
        const at = output.kind.position.z?.value;
        const here =
            z !== null &&
            at?.kind === 'value' &&
            Math.abs(at.value - z) <= 1e-9 * Math.max(1, Math.abs(z));
        return { slot: name as Slot, here };
    }

    async function pickJob(id: string) {
        jobId = id;
        results = null;
        error = null;
        chosen = { Ex: -1, Ey: -1, Hx: -1, Hy: -1 };
        if (!id) return;
        try {
            results = ok(await api.results(id)).data;
        } catch (failure) {
            error = errorMessage(failure);
            return;
        }
        // Prefill each slot with a probe of its field and component in the first run, one at
        // the plane if there is one.
        const first = signals[0]?.terminal;
        const here = { Ex: false, Ey: false, Hx: false, Hy: false };
        signals.forEach((entry, index) => {
            const found = slotOf(entry);
            const sameRun =
                entry.terminal?.excitation === first?.excitation &&
                entry.terminal?.mode === first?.mode;
            if (!found || !sameRun || here[found.slot]) return;
            if (chosen[found.slot] < 0 || found.here) {
                chosen[found.slot] = index;
                here[found.slot] = found.here;
            }
        });
    }

    async function load(index: number): Promise<Recorded | null> {
        const entry = signals[index];
        if (!entry || entry.data.type !== 'time_signal') return null;
        const array = await loadArray(jobId, entry.output, entry.data.values);
        return { start: entry.data.start, step: entry.data.step, values: array.data };
    }

    async function importField() {
        busy = true;
        error = null;
        try {
            const [ex, ey, hx, hy] = await Promise.all(slots.map((slot) => load(chosen[slot])));
            await commit(fieldData([ex, ey], [hx, hy]));
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = false;
        }
    }

    const anyChosen = $derived(slots.some((slot) => chosen[slot] >= 0));
</script>

<section class="grid gap-3">
    <div class="flex items-center gap-1">
        <h3 class="eyebrow">Import from a job</h3>
        <Help title="Import from a job">
            <p>
                Pick a finished job and the probes that recorded E and H at the plane: the
                tangential components it lacks are zero.
            </p>
            <p>H is moved onto the times of E.</p>
        </Help>
    </div>
    <select
        class="control"
        aria-label="Job to import from"
        value={jobId}
        onchange={(event) => pickJob(event.currentTarget.value)}>
        <option value="">Choose a job…</option>
        {#each finished as job (job.id)}
            <option value={job.id}>
                {job.setup_name} · {shortId(job.id)} · {formatDateTime(job.submitted_at)}
            </option>
        {/each}
    </select>
    {#if results}
        {#if signals.length === 0}
            <p class="text-muted">This job has no probe time signals.</p>
        {:else}
            <div class="grid grid-cols-2 gap-3">
                {#each slots as slot (slot)}
                    <label class="grid gap-1">
                        <span class="label">{slot}</span>
                        <select
                            class="control"
                            value={chosen[slot]}
                            onchange={(event) =>
                                (chosen[slot] = Number(event.currentTarget.value))}>
                            <option value={-1}>None (zero)</option>
                            {#each signals as entry, index (index)}
                                <option value={index}>{label(entry)}</option>
                            {/each}
                        </select>
                    </label>
                {/each}
            </div>
            <div>
                <button
                    type="button"
                    class="btn btn-secondary"
                    disabled={!anyChosen || busy}
                    onclick={importField}>
                    {busy ? 'Importing…' : 'Import'}
                </button>
            </div>
        {/if}
    {/if}
    {#if error}
        <p class="text-danger">{error}</p>
    {/if}
</section>
