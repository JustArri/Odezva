<script lang="ts">
    import { workspaceCanvas } from '$lib/state/workspace';

    const canvas = workspaceCanvas();
</script>

{#if canvas()}
    {@const draw = canvas()!}
    <div class="relative flex min-w-0 flex-1 flex-col">{@render draw()}</div>
{/if}
