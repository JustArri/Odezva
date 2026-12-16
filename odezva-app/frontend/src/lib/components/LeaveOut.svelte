<script lang="ts">
    import type { ProjectDetails, SolverSetupString } from '$lib/generated/editor/models';
    import { treeRows } from '$lib/tree';
    import {
        isLeftOut,
        leavingOutExcitation,
        leftOutByGroup,
        leftOutSummary,
        withLeftOut,
        type LeftOutKind
    } from '$lib/leaveOut';

    let {
        details,
        setup,
        commit
    }: {
        details: ProjectDetails;
        /** The setup as written. */
        setup: SolverSetupString;
        commit: (setup: SolverSetupString) => Promise<unknown>;
    } = $props();

    const summary = $derived(leftOutSummary(setup.disabled));
    let open = $state<boolean | null>(null);
    const shown = $derived(open ?? summary !== '');
    const rows = $derived(treeRows(details, new Set()));

    function toggle(kind: LeftOutKind, id: number, on: boolean) {
        if (kind === 'excitations' && on) return commit(leavingOutExcitation(setup, id));
        return commit({ ...setup, disabled: withLeftOut(setup.disabled, kind, id, on) });
    }

    const lists = $derived(
        [
            { kind: 'elements' as const, title: 'Elements', items: details.elements },
            { kind: 'excitations' as const, title: 'Excitations', items: details.excitations },
            { kind: 'outputs' as const, title: 'Outputs', items: details.outputs }
        ].filter((list) => list.items.length)
    );
</script>

{#snippet box(kind: LeftOutKind, id: number, label: string, implied: string | null)}
    <label class="flex items-center gap-2 text-sm" class:text-muted={implied}>
        <input
            type="checkbox"
            disabled={implied === 'with its group'}
            checked={isLeftOut(setup.disabled, kind, id) || implied === 'with its group'}
            onchange={(event) => toggle(kind, id, event.currentTarget.checked)} />
        <span class="truncate">{label}</span>
        {#if implied}
            <span class="text-faint text-xs">{implied}</span>
        {/if}
    </label>
{/snippet}

<section class="grid gap-2">
    <button
        type="button"
        class="eyebrow flex items-center gap-2 text-left"
        aria-expanded={shown}
        onclick={() => (open = !shown)}>
        <span>{shown ? '▾' : '▸'} Leave out</span>
        {#if summary}
            <span class="text-muted normal-case">{summary}</span>
        {/if}
    </button>
    {#if shown}
        <p class="text-muted text-xs">
            What this setup leaves out is not in its model: its runs see the project as if it were
            deleted. Use it to keep several variants in one project.
        </p>
        {#if rows.length}
            <div class="grid gap-1">
                <span class="label">Geometry</span>
                <ul class="grid gap-1">
                    {#each rows as row (`${row.kind}:${row.item.id}`)}
                        {@const kind = row.kind === 'group' ? 'groups' : 'objects'}
                        {@const implied = leftOutByGroup(details, setup.disabled, row.item.parent)
                            ? 'with its group'
                            : !row.item.enabled
                              ? 'disabled in the project'
                              : null}
                        <li style:padding-left="{row.depth * 1.25}rem">
                            {@render box(kind, row.item.id, row.item.name, implied)}
                        </li>
                    {/each}
                </ul>
            </div>
        {/if}
        {#each lists as list (list.kind)}
            <div class="grid gap-1">
                <span class="label">{list.title}</span>
                <ul class="grid gap-1">
                    {#each list.items as item (item.id)}
                        <li>{@render box(list.kind, item.id, item.name, null)}</li>
                    {/each}
                </ul>
            </div>
        {/each}
    {/if}
</section>
