<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import folderPlus from '@iconify-icons/lucide/folder-plus';
    import chevron from '@iconify-icons/lucide/chevron-right';
    import folder from '@iconify-icons/lucide/folder';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        GroupInfo,
        GroupPatch,
        ObjectInfo,
        ObjectPatch
    } from '$lib/generated/editor/models';
    import {
        appendGroup,
        appendObject,
        confirmDeleteGroup,
        confirmDeleteObject
    } from '$lib/objects';
    import { interval, objectSpans, zRange } from '$lib/geometry';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectGroup, selectedGroup, selectedId } from '$lib/selection';
    import { cssColor } from '$lib/materials';
    import { shapeSummary } from '$lib/shapes';
    import { groupContentBounds, isInside, middle, shapeBounds, treeRows } from '$lib/tree';
    import { formPane, workspaceCanvas } from '$lib/state/workspace';
    import ShapeFields from './ShapeFields.svelte';
    import TransformFields from './TransformFields.svelte';
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formatNumber, lengthUnits } from '$lib/units';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();
    const details = $derived(store.details!);
    const groups = $derived(details.groups ?? []);
    const object = $derived(details.geometry.find((entry) => entry.id === selectedId()) ?? null);
    const group = $derived(groups.find((entry) => entry.id === selectedGroup()) ?? null);
    const unit = $derived(lengthUnits[details.units.length]);
    const flat = $derived(details.domain.dimension === 'two');
    const materialOf = (id: number) => details.materials.find((material) => material.id === id);

    let collapsed = $state(new Set<number>());
    const rows = $derived(treeRows(details, collapsed));
    let error = $state<string | null>(null);

    /** Where new entries go: into the selected group, or beside the selected object. */
    const parent = $derived(group ? group.id : (object?.parent ?? null));

    async function attempt(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const addObject = () =>
        attempt(async () =>
            select(store.id, 'geometry', await appendObject(store, details, parent))
        );
    const addGroup = () =>
        attempt(async () => selectGroup(store.id, await appendGroup(store, details, parent)));

    const patch = (id: number, fields: ObjectPatch) => edits.objects.update(store, id, fields);
    const patchGroup = (id: number, fields: GroupPatch) => edits.groups.update(store, id, fields);

    const removeObject = (target: ObjectInfo) =>
        attempt(async () => {
            if (await confirmDeleteObject(store, target)) await select(store.id, 'geometry', null);
        });
    const removeGroup = (target: GroupInfo) =>
        attempt(async () => {
            if (await confirmDeleteGroup(store, target)) await select(store.id, 'geometry', null);
        });

    function toggle(id: number) {
        const next = new Set(collapsed);
        if (!next.delete(id)) next.add(id);
        collapsed = next;
    }

    function bounds(target: ObjectInfo): string {
        if (flat) return shapeSummary(details, target, unit);
        const span = objectSpans(details).find((entry) => entry.id === target.id);
        if (!span) return target.enabled ? 'invalid bounds' : 'off';
        return `${formatNumber(span.start)} … ${formatNumber(span.end)} ${unit}`;
    }

    /** Groups a group may move into: not itself or one inside it. */
    const parentsFor = (target: GroupInfo) =>
        groups.filter((entry) => !isInside(details, entry.id, target.id));

    function keydown(event: KeyboardEvent) {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        const index = rows.findIndex((row) =>
            row.kind === 'group' ? row.item.id === group?.id : row.item.id === object?.id
        );
        const next = rows[index + (event.key === 'ArrowDown' ? 1 : -1)];
        if (!next) return;
        if (next.kind === 'group') selectGroup(store.id, next.item.id);
        else select(store.id, 'geometry', next.item.id);
    }
</script>

{#snippet groupPicker(
    value: number | null | undefined,
    options: GroupInfo[],
    change: (id: number | null) => void
)}
    <label class="flex flex-col gap-1">
        <span class="label">In group</span>
        <select
            class="control"
            value={value ?? ''}
            onchange={(event) => {
                const raw = event.currentTarget.value;
                change(raw === '' ? null : Number(raw));
            }}>
            <option value="">(top)</option>
            {#each options as option (option.id)}
                <option value={option.id}>{option.name}</option>
            {/each}
        </select>
    </label>
{/snippet}

<div class="flex h-full min-h-0">
    <div class="border-line flex min-h-0 w-72 shrink-0 flex-col border-r">
        <div class="border-line flex h-9 shrink-0 items-center gap-1 border-b px-3">
            <h2 class="font-semibold">Geometry</h2>
            <span class="label">{details.geometry.length}</span>
            <button
                type="button"
                class="btn btn-sm text-accent hover:bg-hover ml-auto gap-1"
                title={parent == null ? 'Add an object' : 'Add an object to the group'}
                onclick={addObject}>
                <Icon icon={plus} class="size-3.5" />
                New
            </button>
            <button
                type="button"
                class="btn btn-sm text-accent hover:bg-hover size-7 px-0"
                title={parent == null ? 'Add a group' : 'Add a group inside the group'}
                aria-label="Add a group"
                onclick={addGroup}>
                <Icon icon={folderPlus} class="size-3.5" />
            </button>
        </div>
        <ul
            class="flex min-h-0 flex-1 flex-col gap-px overflow-auto py-2 outline-none"
            role="listbox"
            aria-label="Geometry"
            tabindex="0"
            onkeydown={keydown}>
            {#each rows as row (`${row.kind}-${row.item.id}`)}
                {#if row.kind === 'group'}
                    {@const entry = row.item}
                    <li
                        role="option"
                        aria-selected={entry.id === group?.id}
                        class={[
                            'mx-2 flex cursor-pointer items-center gap-1 rounded-md py-1.5 pr-2.5 transition-colors',
                            entry.id === group?.id ? 'selected-row' : 'hover:bg-row'
                        ]}
                        style:padding-left="{0.25 + row.depth}rem"
                        onclick={() => selectGroup(store.id, entry.id)}
                        onkeydown={() => {}}>
                        <button
                            type="button"
                            class="text-muted hover:text-fg size-5 shrink-0"
                            aria-label={collapsed.has(entry.id) ? 'Expand' : 'Collapse'}
                            onclick={(event) => {
                                event.stopPropagation();
                                toggle(entry.id);
                            }}>
                            <Icon
                                icon={chevron}
                                class={[
                                    'size-3.5 transition-transform',
                                    !collapsed.has(entry.id) && 'rotate-90'
                                ]} />
                        </button>
                        <Icon icon={folder} class="text-muted size-3.5 shrink-0" />
                        <span class="truncate" class:text-muted={!entry.enabled}>{entry.name}</span>
                        <span class="text-muted ml-auto text-xs">
                            {entry.enabled ? row.size : 'disabled'}
                        </span>
                    </li>
                {:else}
                    {@const entry = row.item}
                    {@const material = materialOf(entry.material)}
                    <li
                        role="option"
                        aria-selected={entry.id === object?.id}
                        class={[
                            'mx-2 cursor-pointer rounded-md py-1.5 pr-2.5 transition-colors',
                            entry.id === object?.id ? 'selected-row' : 'hover:bg-row'
                        ]}
                        style:padding-left="{0.625 + row.depth + (row.depth ? 0.5 : 0)}rem"
                        onclick={() => select(store.id, 'geometry', entry.id)}
                        onkeydown={() => {}}>
                        <div class="flex items-center gap-2">
                            <span
                                class="border-line-strong size-3 shrink-0 rounded-sm border"
                                style:background={cssColor(material)}>
                            </span>
                            <span class="truncate" class:text-muted={!entry.enabled}>
                                {entry.name}
                            </span>
                            {#if !entry.enabled}
                                <span class="text-muted ml-auto text-xs">disabled</span>
                            {:else if entry.priority}
                                <span class="text-muted ml-auto text-xs" title="Priority">
                                    ▲{entry.priority}
                                </span>
                            {/if}
                        </div>
                        <div class="text-muted truncate pl-5 text-xs tabular-nums">
                            {material?.name ?? '?'} · {bounds(entry)}
                        </div>
                    </li>
                {/if}
            {:else}
                <li class="text-muted px-3 py-2">No objects: the domain has no size yet.</li>
            {/each}
        </ul>
    </div>

    <WorkspaceCanvas />

    <div class={formPane(canvas())}>
        {#if object}
            {@const target = object}
            {@const local = shapeBounds(target)}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Object name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label">Material</span>
                        <select
                            class="control"
                            value={target.material}
                            onchange={(event) =>
                                attempt(() =>
                                    patch(target.id, {
                                        material: Number(event.currentTarget.value)
                                    })
                                )}>
                            {#each details.materials as material (material.id)}
                                <option value={material.id}>{material.name}</option>
                            {/each}
                        </select>
                    </label>
                    <label class="flex flex-col gap-1">
                        <span class="label">Priority</span>
                        <input
                            class="control w-20 tabular-nums"
                            type="number"
                            step="1"
                            title="Where objects overlap, the higher priority wins; among equals, the later object."
                            value={target.priority}
                            onchange={(event) => {
                                const priority = Number(event.currentTarget.value);
                                if (Number.isInteger(priority))
                                    attempt(() => patch(target.id, { priority }));
                            }} />
                    </label>
                    {#if groups.length}
                        {@render groupPicker(target.parent, groups, (id) =>
                            attempt(() => patch(target.id, { parent: id }))
                        )}
                    {/if}
                    <label class="flex h-8 items-center gap-2">
                        <input
                            type="checkbox"
                            checked={target.enabled}
                            onchange={(event) =>
                                attempt(() =>
                                    patch(target.id, { enabled: event.currentTarget.checked })
                                )} />
                        <span>Enabled</span>
                    </label>
                    <button
                        type="button"
                        class="btn btn-danger"
                        onclick={() => removeObject(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if flat}
                    <section class="grid gap-2">
                        <ShapeFields
                            shape={target.shape}
                            {unit}
                            commit={(shape) => patch(target.id, { shape })} />
                        <p class="text-muted text-xs">
                            Values must be constant. Where objects overlap, the higher priority
                            wins, and among equals the later object. A disabled object stays in the
                            project but not in the model or the view.
                        </p>
                    </section>
                {:else}
                    {@const range = zRange(target.shape)}
                    <section class="grid gap-2">
                        <h3 class="font-semibold">Interval along z</h3>
                        <div class="grid grid-cols-2 gap-3">
                            <ExprInput
                                label="Start"
                                {unit}
                                info={range.start}
                                commit={(start) =>
                                    patch(target.id, {
                                        shape: interval(start, range.end.expression)
                                    })} />
                            <ExprInput
                                label="End"
                                {unit}
                                info={range.end}
                                commit={(end) =>
                                    patch(target.id, {
                                        shape: interval(range.start.expression, end)
                                    })} />
                        </div>
                        <p class="text-muted text-xs">
                            Bounds must be constant. Where objects overlap, the higher priority
                            wins, and among equals the later object. A disabled object stays in the
                            project but not in the model or the view.
                        </p>
                    </section>
                {/if}
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    center={local && middle(local)}
                    commit={(transform) => patch(target.id, { transform })} />
            </div>
        {:else if group}
            {@const target = group}
            {@const inside = groupContentBounds(details, target.id)}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Group name</span>
                        <TextCell
                            boxed
                            label="Group name"
                            value={target.name}
                            commit={(name) => patchGroup(target.id, { name: name.trim() })} />
                    </div>
                    {@render groupPicker(target.parent, parentsFor(target), (id) =>
                        attempt(() => patchGroup(target.id, { parent: id }))
                    )}
                    <label class="flex h-8 items-center gap-2">
                        <input
                            type="checkbox"
                            checked={target.enabled}
                            onchange={(event) =>
                                attempt(() =>
                                    patchGroup(target.id, {
                                        enabled: event.currentTarget.checked
                                    })
                                )} />
                        <span>Enabled</span>
                    </label>
                    <button
                        type="button"
                        class="btn btn-danger"
                        onclick={() => removeGroup(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    center={inside && middle(inside)}
                    commit={(transform) => patchGroup(target.id, { transform })} />
                <p class="text-muted text-xs">
                    A group's transform moves everything in it, after their own transforms. A
                    disabled group takes what is in it out of the model. New objects and groups go
                    into the selected group.
                </p>
            </div>
        {:else}
            <p class="text-muted p-5">Select an object or a group, or create one.</p>
        {/if}
    </div>
</div>
