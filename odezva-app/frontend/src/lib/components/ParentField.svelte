<script lang="ts">
    import type { NodeRef, PlacingPatch } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { nodeChoices } from '$lib/anchors';
    import { projectContext } from '$lib/state/context';

    let {
        parent,
        commit
    }: {
        parent: NodeRef | null | undefined;
        commit: (patch: PlacingPatch) => Promise<unknown>;
    } = $props();

    const project = projectContext();
    const details = $derived(project()!.details!);
    const choices = $derived(nodeChoices(details));

    let error = $state<string | null>(null);

    async function set(value: string) {
        error = null;
        try {
            await commit({ parent: value ? Number(value) : null });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<div class="grid gap-1">
    <label class="grid gap-1 text-xs">
        <span class="text-muted">In node</span>
        <select
            class="input"
            value={typeof parent === 'number' ? String(parent) : ''}
            onchange={(event) => set(event.currentTarget.value)}>
            <option value="">None: the project's frame</option>
            {#each choices as choice (choice.id)}
                <option value={String(choice.id)}>{choice.path}</option>
            {/each}
        </select>
    </label>
    <p class="text-muted text-xs">
        In a node, its points are in the node's frame: it moves and turns with it, is left out with
        it, and goes when the node is deleted with its contents.
    </p>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
</div>
