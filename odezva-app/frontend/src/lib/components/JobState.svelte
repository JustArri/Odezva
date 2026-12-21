<script lang="ts">
    import type { JobState } from '$lib/generated/runtime/models';
    import { phaseLabels } from '$lib/state/jobs.svelte';

    /**
     * `compact`: the badge with a progress bar under it, for table rows.
     * `badge`: no progress message, for where it is shown in full.
     */
    let {
        state,
        compact = false,
        badge = false
    }: { state: JobState; compact?: boolean; badge?: boolean } = $props();

    const fraction = $derived(state.type === 'running' ? state.progress.fraction : null);
</script>

<span
    class={[
        'inline-flex max-w-full min-w-0 gap-2',
        compact ? 'flex-col items-start gap-1' : 'items-center'
    ]}>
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
        <span
            class={['bg-inset block h-1 overflow-hidden rounded', compact ? 'w-full' : 'w-20']}
            aria-hidden="true">
            <span
                class={['bg-accent block h-full', fraction == null && 'w-1/3 animate-pulse']}
                style:width={fraction != null ? `${Math.round(fraction * 100)}%` : undefined}>
            </span>
        </span>
        {#if !compact && !badge}
            {@const text = state.progress.message || phaseLabels[state.progress.phase]}
            <span class="text-muted min-w-0 truncate text-xs" title={text}>{text}</span>
        {/if}
    {/if}
</span>
