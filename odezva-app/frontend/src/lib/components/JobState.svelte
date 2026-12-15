<script lang="ts">
    import type { JobState } from '$lib/generated/runtime/models';
    import { phaseLabels } from '$lib/state/jobs.svelte';

    let { state }: { state: JobState } = $props();

    const fraction = $derived(state.type === 'running' ? state.progress.fraction : null);
</script>

<span class="inline-flex items-center gap-2">
    <span
        class={[
            'rounded px-1.5 py-px text-xs',
            state.type === 'queued' && 'bg-inset text-muted',
            state.type === 'running' && 'bg-accent-soft text-accent',
            state.type === 'finished' && 'bg-ok-soft text-ok',
            state.type === 'failed' && 'bg-danger-soft text-danger',
            state.type === 'cancelled' && 'bg-inset text-faint'
        ]}>
        {state.type}
    </span>
    {#if state.type === 'running'}
        <span class="bg-inset h-1 w-20 overflow-hidden rounded" aria-hidden="true">
            <span
                class={['bg-accent block h-full', fraction == null && 'w-1/3 animate-pulse']}
                style:width={fraction != null ? `${Math.round(fraction * 100)}%` : undefined}>
            </span>
        </span>
        <span class="text-muted truncate text-xs">
            {state.progress.message || phaseLabels[state.progress.phase]}
        </span>
    {/if}
</span>
