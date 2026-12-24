<script lang="ts">
    import Help from './Help.svelte';
    import type { ProjectDetails, SolverSetupString } from '$lib/generated/editor/models';
    import { treeRows } from '$lib/tree';
    import {
        isLeftOut,
        leavingOutExcitation,
        leftOutByGroup,
        leftOutByTag,
        leftOutSummary,
        withLeftOut,
        withTagLeftOut,
        type LeftOutKind,
        loadLeftOutBy
    } from '$lib/leaveOut';
    import { tagsOf } from '$lib/tags.svelte';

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

    const known = $derived(tagsOf(details));
    /** The geometry's tags, and those the setup names that nothing has now. */
    const tags = $derived([
        ...known.map((info) => ({ tag: info.tag, unused: false })),
        ...(setup.disabled?.tags ?? [])
            .filter((tag) => !known.some((info) => info.tag === tag))
            .map((tag) => ({ tag, unused: true }))
    ]);
    const leavesOutTag = (tag: string) => setup.disabled?.tags?.includes(tag) ?? false;
    const toggleTag = (tag: string, on: boolean) =>
        commit({ ...setup, disabled: withTagLeftOut(setup.disabled, tag, on) });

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
            disabled={implied?.startsWith('with ')}
            checked={isLeftOut(setup.disabled, kind, id) || (implied?.startsWith('with ') ?? false)}
            onchange={(event) => toggle(kind, id, event.currentTarget.checked)} />
        <span class="truncate">{label}</span>
        {#if implied}
            <span class="text-faint text-xs">{implied}</span>
        {/if}
    </label>
{/snippet}

<section class="grid gap-2">
    <div class="flex items-center gap-1.5">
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
        <Help title="Leave out">
            <p>
                What this setup leaves out is not in its model: its runs see the project as if it
                were deleted.
            </p>
            <p>Use it to keep several variants in one project.</p>
        </Help>
    </div>
    {#if shown}
        {#if tags.length}
            <div class="grid gap-1">
                <span class="label flex items-center gap-1">
                    Tags
                    <Help title="Tags">
                        <p>
                            A tag takes its nodes and what is in them, and on boards its layer or
                            net.
                        </p>
                    </Help>
                </span>
                <ul class="grid gap-1">
                    {#each tags as entry (entry.tag)}
                        <li>
                            <label class="flex items-center gap-2 text-sm">
                                <input
                                    type="checkbox"
                                    checked={leavesOutTag(entry.tag)}
                                    onchange={(event) =>
                                        toggleTag(entry.tag, event.currentTarget.checked)} />
                                <span class="truncate">{entry.tag}</span>
                                {#if entry.unused}
                                    <span class="text-faint text-xs">on nothing now</span>
                                {/if}
                            </label>
                        </li>
                    {/each}
                </ul>
            </div>
        {/if}
        {#if rows.length}
            <div class="grid gap-1">
                <span class="label">Geometry</span>
                <ul class="grid gap-1">
                    {#each rows as row (`${row.kind}:${row.item.id}`)}
                        {@const tag = leftOutByTag(details, setup.disabled, row.item.id)}
                        {@const implied = leftOutByGroup(details, setup.disabled, row.item.parent)
                            ? 'with its group'
                            : tag != null
                              ? `with ${tag}`
                              : !row.item.enabled
                                ? 'disabled in the project'
                                : null}
                        <li style:padding-left="{row.depth * 1.25}rem">
                            {@render box('geometry', row.item.id, row.item.name, implied)}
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
                        <li>
                            {@render box(
                                list.kind,
                                item.id,
                                item.name,
                                loadLeftOutBy(details, setup.disabled, item)
                            )}
                        </li>
                    {/each}
                </ul>
            </div>
        {/each}
    {/if}
</section>
