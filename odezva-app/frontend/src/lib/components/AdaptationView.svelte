<script lang="ts">
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { SolverSetupString } from '$lib/generated/editor/models';
    import type { Adaptation, Job } from '$lib/generated/runtime/models';
    import { adaptationRecord } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { toSource } from '$lib/source';
    import { formatNumber } from '$lib/units';
    import Help from './Help.svelte';

    let { job, store }: { job: Job; store: ProjectStore } = $props();

    let record = $state<Adaptation | null>(null);
    let error = $state<string | null>(null);
    let applied = $state<number | null>(null);

    // The record changes as passes start and end, which the job's parts
    // and progress say; refetched then.
    const version = $derived(
        `${job.id} ${job.state.type} ${job.parts?.length ?? 0} ${job.state.type === 'running' ? job.state.progress.message : ''}`
    );
    $effect(() => {
        void version;
        const id = job.id;
        let current = true;
        adaptationRecord(id)
            .then((found) => {
                if (current) record = found;
            })
            .catch((failure) => {
                if (current) error = errorMessage(failure);
            });
        return () => {
            current = false;
        };
    });

    const labels: Record<string, string> = {
        cells_per_wavelength: 'Cells per wavelength',
        cells_per_radius: 'Cells per radius',
        edge_refinement: 'Metal edge refinement'
    };
    const keys = $derived(Object.keys(record?.start ?? {}));
    const outcomes: Record<string, string> = {
        settled:
            'Settled: the last pass changed the S-parameters by at most the tolerance; its settings are the ones to use.',
        unsettled:
            'Not settled within the most passes: the last pass is the finest, but the S-parameters still moved.',
        stopped: 'Stopped: a pass failed or was cancelled.'
    };
    const setup = $derived(store.details?.setups.find((entry) => entry.id === job.setup) ?? null);

    async function apply(index: number) {
        if (!record || !setup) return;
        const source = toSource(setup.setup) as SolverSetupString;
        const raised = Object.fromEntries(
            Object.entries(record.passes[index].settings).map(([key, value]) => [
                key,
                String(value)
            ])
        );
        try {
            await edits.setups.update(store, setup.id, {
                setup: { ...source, settings: { ...source.settings, ...raised } }
            });
            applied = index;
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<section class="grid gap-2">
    <div class="flex items-center gap-1.5">
        <h3 class="eyebrow">Mesh passes</h3>
        {#if record}
            <Help title="Mesh passes">
                <p>Each pass multiplies the setup's settings by {record.settings.factor}.</p>
                <p>
                    They settle once no S-parameter moves by more than {record.settings.tolerance}
                    from the pass before, after {record.settings.min_passes} to {record.settings
                        .max_passes} passes.
                </p>
            </Help>
        {/if}
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
    {#if record}
        <table class="w-fit text-xs tabular-nums">
            <thead>
                <tr class="text-muted text-left">
                    <th class="pr-5 font-normal">Pass</th>
                    {#each keys as key (key)}
                        <th class="pr-5 text-right font-normal">{labels[key] ?? key}</th>
                    {/each}
                    <th class="pr-5 font-normal">State</th>
                    <th class="pr-5 text-right font-normal">Largest |ΔS|</th>
                    <th></th>
                </tr>
            </thead>
            <tbody>
                {#each record.passes as pass, index (pass.job)}
                    <tr class="border-line border-t">
                        <td class="py-1 pr-5">{index + 1}</td>
                        {#each keys as key (key)}
                            <td class="py-1 pr-5 text-right">{formatNumber(pass.settings[key])}</td>
                        {/each}
                        <td class="py-1 pr-5" title={pass.error ?? undefined}>
                            {pass.state}{pass.error ? ` · ${pass.error}` : ''}
                        </td>
                        <td class="py-1 pr-5 text-right">
                            {pass.change == null ? '' : pass.change.toPrecision(3)}
                        </td>
                        <td class="py-1">
                            {#if pass.state === 'done' && setup}
                                <button
                                    type="button"
                                    class="btn btn-ghost btn-sm text-accent"
                                    title="Write this pass's settings into the setup ‘{setup.name}’"
                                    onclick={() => apply(index)}>
                                    {applied === index ? 'Applied' : 'Use'}
                                </button>
                            {/if}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
        {#if record.outcome}
            <p class="text-xs">{outcomes[record.outcome]}</p>
        {/if}
        {#if !setup}
            <p class="text-muted text-xs">
                Open the project with its setup to use a pass's settings.
            </p>
        {/if}
    {:else if !error}
        <p class="text-muted text-xs">Loading…</p>
    {/if}
</section>
