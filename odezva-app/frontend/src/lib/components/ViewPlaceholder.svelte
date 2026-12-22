<script lang="ts">
    import { untrack } from 'svelte';
    import { fitToPane } from '$lib/fitPane';

    // An empty view where a field's view will be, as tall, while its arrays load.
    let root = $state<HTMLDivElement>();
    let fitHeight = $state<number | null>(null);
    const height = $derived(Math.max(360, Math.min(1400, fitHeight ?? 480)));
    $effect(() => {
        const element = root;
        if (!element) return;
        return fitToPane(
            element,
            () => untrack(() => height),
            (fitted) => (fitHeight = fitted)
        );
    });
</script>

<div
    bind:this={root}
    class="bg-inset relative flex min-w-0 items-center justify-center"
    style:height="{height}px">
    <span class="text-muted text-xs">Loading…</span>
</div>
