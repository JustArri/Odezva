<script lang="ts">
    let { title, children }: { title: string; children?: import('svelte').Snippet } = $props();
</script>

<div class="p-6">
    <h1 class="text-base font-semibold">{title}</h1>
    <div class="text-muted mt-2 max-w-prose">{@render children?.()}</div>
</div>
