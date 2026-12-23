<script lang="ts">
    import Help from './Help.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import type { SetupId } from '$lib/generated/editor/models';
    import type { AdaptSettings } from '$lib/generated/runtime/models';
    import { RunRefused, runMeshPasses, shortId } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';

    let { store, setup }: { store: ProjectStore; setup: SetupId } = $props();

    let open = $state(false);
    let settings = $state<AdaptSettings>({
        factor: 1.3,
        tolerance: 0.02,
        min_passes: 2,
        max_passes: 5
    });
    let busy = $state(false);
    let message = $state<string | null>(null);
    let error = $state<string | null>(null);

    async function start() {
        busy = true;
        error = null;
        message = null;
        try {
            const job = await runMeshPasses(store.id, setup, { ...settings });
            message = `Running as job ${shortId(job.id)}: follow it under Jobs, where its passes can be applied to the setup.`;
        } catch (caught) {
            error =
                caught instanceof RunRefused
                    ? `${caught.message}${caught.issues.length ? `: ${caught.issues.map((issue) => issue.message).join('; ')}` : ''}`
                    : errorMessage(caught);
        } finally {
            busy = false;
        }
    }
</script>

<div class="grid gap-2">
    <div class="flex items-center gap-1.5">
        <button
            type="button"
            class="flex items-center gap-2 text-left text-sm"
            aria-expanded={open}
            onclick={() => (open = !open)}>
            <span class="font-semibold">{open ? '▾' : '▸'} Mesh passes</span>
            <span class="text-muted text-xs">refine until the S-parameters settle</span>
        </button>
        <Help title="Mesh passes">
            <!-- prettier-ignore -->
            <p>
                Runs the setup again and again, its cells per wavelength, cells per radius and metal
                edge refinement multiplied by the factor each pass, until no S-parameter moves by
                more than the tolerance (
                <code>|ΔS|</code>) from the pass before.
            </p>
            <p>The settings it ends with can then be written into the setup.</p>
        </Help>
    </div>
    {#if open}
        <div class="grid grid-cols-4 gap-3">
            <label class="flex flex-col gap-1">
                <span class="label">Factor</span>
                <input
                    class="control"
                    type="number"
                    min="1.05"
                    max="4"
                    step="0.05"
                    bind:value={settings.factor} />
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">Tolerance, |ΔS|</span>
                <input
                    class="control"
                    type="number"
                    min="0.0001"
                    step="0.005"
                    bind:value={settings.tolerance} />
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">Passes at least</span>
                <input
                    class="control"
                    type="number"
                    min="2"
                    max="10"
                    step="1"
                    bind:value={settings.min_passes} />
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">At most</span>
                <input
                    class="control"
                    type="number"
                    min="2"
                    max="10"
                    step="1"
                    bind:value={settings.max_passes} />
            </label>
        </div>
        <div class="flex items-center gap-3">
            <button type="button" class="btn btn-secondary w-fit" disabled={busy} onclick={start}>
                {busy ? 'Starting…' : 'Run mesh passes'}
            </button>
            {#if message}
                <span class="text-muted text-xs">{message}</span>
            {/if}
        </div>
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}
    {/if}
</div>
