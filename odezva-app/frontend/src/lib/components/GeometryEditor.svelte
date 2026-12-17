<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import chevron from '@iconify-icons/lucide/chevron-right';
    import shapes from '@iconify-icons/lucide/shapes';
    import arrowUp from '@iconify-icons/lucide/arrow-up';
    import arrowDown from '@iconify-icons/lucide/arrow-down';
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
    import {
        children,
        groupContentBounds,
        isInside,
        middle,
        shapeBounds,
        treeRows,
        type Row
    } from '$lib/tree';
    import { formPane, workspaceCanvas } from '$lib/state/workspace';
    import ShapeFields from './ShapeFields.svelte';
    import { solidSummary } from '$lib/solids';
    import TransformFields from './TransformFields.svelte';
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formatNumber, lengthUnits } from '$lib/units';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';
    import { setupsLeavingOut } from '$lib/leaveOut';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();
    const details = $derived(store.details!);
    const groups = $derived(details.groups ?? []);
    const object = $derived(details.geometry.find((entry) => entry.id === selectedId()) ?? null);
    const group = $derived(groups.find((entry) => entry.id === selectedGroup()) ?? null);
    const unit = $derived(lengthUnits[details.units.length]);
    const flat = $derived(details.domain.dimension === 'two');
    const space = $derived(details.domain.dimension === 'three');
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
        if (space) return solidSummary(details, target, unit);
        const span = objectSpans(details).find((entry) => entry.id === target.id);
        if (!span) return target.enabled ? 'invalid bounds' : 'off';
        return `${formatNumber(span.start)} … ${formatNumber(span.end)} ${unit}`;
    }

    /** Groups a group may move into: not itself or one inside it. */
    const parentsFor = (target: GroupInfo) =>
        groups.filter((entry) => !isInside(details, entry.id, target.id));

    // ---- Order: the last in the list is in front, where objects overlap.

    type Node = { kind: 'group' | 'object'; id: number };
    const nodeOf = (row: Row): Node => ({ kind: row.kind, id: row.item.id });
    const same = (a: Node, b: Node) => a.kind === b.kind && a.id === b.id;

    /** Moves a node into `parent` at `index` among the others there; none puts it last. */
    function move(node: Node, parentId: number | null, index: number | null) {
        // Always an index: without one the editor moves only a node that changes parent.
        const fields = { parent: parentId, index: index ?? children(details, parentId).length };
        return attempt(() =>
            node.kind === 'object' ? patch(node.id, fields) : patchGroup(node.id, fields)
        );
    }

    /** One step up or down among its siblings. */
    function step(node: Node, by: -1 | 1) {
        const info =
            node.kind === 'object'
                ? details.geometry.find((entry) => entry.id === node.id)
                : groups.find((entry) => entry.id === node.id);
        if (!info) return;
        const siblings = children(details, info.parent ?? null);
        const index = info.index + by;
        if (index < 0 || index >= siblings.length) return;
        return move(node, info.parent ?? null, index);
    }

    const selectedNode = $derived<Node | null>(
        object ? { kind: 'object', id: object.id } : group ? { kind: 'group', id: group.id } : null
    );

    /** Where a dragged row would go: before or after a row, or into a group. */
    /** `end`: last at the top, from the empty space below the rows; `row` is the last row. */
    type Drop = { row: Row; place: 'before' | 'after' | 'into' | 'end' };
    let dragged = $state<Node | null>(null);
    /** Whether a row is being dragged: the dragged entry, or inside a dragged group. */
    function isDragged(row: Row) {
        if (!dragged) return false;
        if (same(dragged, nodeOf(row))) return true;
        const within = row.kind === 'group' ? row.item.id : (row.item.parent ?? null);
        return dragged.kind === 'group' && within != null && isInside(details, within, dragged.id);
    }

    /** Below an open group's own row, which comes right before its first entry. */
    const opensInto = (target: Drop) =>
        target.place === 'after' &&
        target.row.kind === 'group' &&
        !collapsed.has(target.row.item.id) &&
        children(details, target.row.item.id).length > 0;

    // Raw: a deep proxy of the row would never equal the row itself.
    let drop = $state.raw<Drop | null>(null);

    function dragOver(event: DragEvent, row: Row) {
        if (!dragged || same(dragged, nodeOf(row))) return;
        // A group cannot go into itself or a group inside it: no row inside it takes it.
        const beside = row.item.parent ?? null;
        if (dragged.kind === 'group' && beside != null && isInside(details, beside, dragged.id))
            return;
        event.preventDefault();
        const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
        const at = (event.clientY - box.top) / box.height;
        const place =
            row.kind === 'group' && at > 0.25 && at < 0.75 ? 'into' : at < 0.5 ? 'before' : 'after';
        drop = { row, place };
    }

    /** Below the last row: the entry goes last at the top. */
    function listDragOver(event: DragEvent & { currentTarget: HTMLElement }) {
        if (!dragged || event.target !== event.currentTarget) return;
        const last = event.currentTarget.lastElementChild;
        const row = rows.at(-1);
        if (!row || !last || event.clientY < last.getBoundingClientRect().bottom) return;
        event.preventDefault();
        drop = { row, place: 'end' };
    }

    function dropOn(event: DragEvent) {
        event.preventDefault();
        const [node, target] = [dragged, drop];
        dragged = null;
        drop = null;
        if (!node || !target) return;
        if (target.place === 'end') return move(node, null, null);
        if (target.place === 'into') return move(node, target.row.item.id, null);
        if (opensInto(target)) return move(node, target.row.item.id, 0);
        const parentId = target.row.item.parent ?? null;
        const others = children(details, parentId).filter(
            (child) => !same({ kind: child.kind, id: child.item.id }, node)
        );
        const at = others.findIndex((child) =>
            same({ kind: child.kind, id: child.item.id }, nodeOf(target.row))
        );
        return move(node, parentId, at + (target.place === 'after' ? 1 : 0));
    }

    function keydown(event: KeyboardEvent) {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        if (event.altKey) {
            if (selectedNode) step(selectedNode, event.key === 'ArrowUp' ? -1 : 1);
            return;
        }
        const index = rows.findIndex((row) =>
            row.kind === 'group' ? row.item.id === group?.id : row.item.id === object?.id
        );
        const next = rows[index + (event.key === 'ArrowDown' ? 1 : -1)];
        if (!next) return;
        if (next.kind === 'group') selectGroup(store.id, next.item.id);
        else select(store.id, 'geometry', next.item.id);
    }
</script>

{#snippet leftOut(setups: string[])}
    {#if setups.length}
        <span
            class="text-faint shrink-0 text-xs"
            title="Left out by {setups.map((name) => `‘${name}’`).join(', ')}">
            off in {setups.length}
            {setups.length === 1 ? 'setup' : 'setups'}
        </span>
    {/if}
{/snippet}

{#snippet dropLine(row: Row)}
    {#if drop?.row === row && drop.place !== 'into'}
        <!-- Indented to the depth the entry lands at. -->
        <span
            class={[
                'bg-accent pointer-events-none absolute right-0 h-0.5 rounded-full',
                drop.place === 'before' ? '-top-px' : '-bottom-px'
            ]}
            style:left="{drop.place === 'end'
                ? 0.25
                : 0.25 + row.depth + (opensInto(drop) ? 1 : 0)}rem">
            <span
                class="border-accent bg-panel absolute -top-[3px] -left-1 size-2 rounded-full border-2">
            </span>
        </span>
    {/if}
{/snippet}

{#snippet order(node: { kind: 'group' | 'object'; id: number })}
    <div class="flex flex-col gap-1">
        <span class="label">Order</span>
        <div class="flex h-8 items-center">
            <button
                type="button"
                class="btn btn-ghost btn-sm size-8 px-0"
                title="Move up the list, behind (Alt+↑)"
                aria-label="Move up"
                onclick={() => step(node, -1)}>
                <Icon icon={arrowUp} class="size-3.5" />
            </button>
            <button
                type="button"
                class="btn btn-ghost btn-sm size-8 px-0"
                title="Move down the list, in front (Alt+↓)"
                aria-label="Move down"
                onclick={() => step(node, 1)}>
                <Icon icon={arrowDown} class="size-3.5" />
            </button>
        </div>
    </div>
{/snippet}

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
                <span class="relative">
                    <Icon icon={shapes} class="size-3.5" />
                    <Icon
                        icon={plus}
                        class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
                </span>
            </button>
        </div>
        <ul
            class="flex min-h-0 flex-1 flex-col gap-px overflow-auto py-2 outline-none"
            role="listbox"
            aria-label="Geometry"
            tabindex="0"
            onkeydown={keydown}
            ondragover={listDragOver}
            ondrop={dropOn}
            ondragleave={(event) => {
                const into = event.relatedTarget as Element | null;
                if (!into || !event.currentTarget.contains(into)) drop = null;
            }}>
            {#each rows as row (`${row.kind}-${row.item.id}`)}
                {#if row.kind === 'group'}
                    {@const entry = row.item}
                    <li
                        role="option"
                        aria-selected={entry.id === group?.id}
                        draggable="true"
                        ondragstart={() => (dragged = nodeOf(row))}
                        ondragend={() => ((dragged = null), (drop = null))}
                        ondragover={(event) => dragOver(event, row)}
                        ondrop={dropOn}
                        class={[
                            'relative mx-2 flex cursor-pointer items-center gap-1 rounded-md py-1.5 pr-2.5 transition-colors',
                            entry.id === group?.id ? 'selected-row' : 'hover:bg-row',
                            drop?.row === row && drop.place === 'into' && 'ring-accent ring-1',
                            isDragged(row) && 'opacity-40'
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
                        <Icon icon={shapes} class="text-muted size-3.5 shrink-0" />
                        <span class="truncate" class:text-muted={!entry.enabled}>{entry.name}</span>
                        {@render leftOut(
                            setupsLeavingOut(details, 'groups', entry.id, entry.parent)
                        )}
                        <span class="text-muted ml-auto text-xs">
                            {entry.enabled ? row.size : 'disabled'}
                        </span>
                        {@render dropLine(row)}
                    </li>
                {:else}
                    {@const entry = row.item}
                    {@const material = materialOf(entry.material)}
                    <li
                        role="option"
                        aria-selected={entry.id === object?.id}
                        draggable="true"
                        ondragstart={() => (dragged = nodeOf(row))}
                        ondragend={() => ((dragged = null), (drop = null))}
                        ondragover={(event) => dragOver(event, row)}
                        ondrop={dropOn}
                        class={[
                            'relative mx-2 cursor-pointer rounded-md py-1.5 pr-2.5 transition-colors',
                            entry.id === object?.id ? 'selected-row' : 'hover:bg-row',
                            drop?.row === row && drop.place === 'into' && 'ring-accent ring-1',
                            isDragged(row) && 'opacity-40'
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
                            {@render leftOut(
                                setupsLeavingOut(details, 'objects', entry.id, entry.parent)
                            )}
                            {#if !entry.enabled}
                                <span class="text-muted ml-auto text-xs">disabled</span>
                            {/if}
                        </div>
                        <div class="text-muted truncate pl-5 text-xs tabular-nums">
                            {material?.name ?? '?'} · {bounds(entry)}
                        </div>
                        {@render dropLine(row)}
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
                    {@render order({ kind: 'object', id: target.id })}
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
                {#if flat || space}
                    <section class="grid gap-2">
                        <ShapeFields
                            shape={target.shape}
                            {unit}
                            {space}
                            commit={(shape) => patch(target.id, { shape })} />
                        <p class="text-muted text-xs">
                            Values must be constant. Where objects overlap, the one later in the
                            list wins: drag rows to reorder them, or use Alt+↑/↓. A disabled object
                            stays in the project but not in the model or the view.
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
                            Bounds must be constant. Where objects overlap, the one later in the
                            list wins: drag rows to reorder them, or use Alt+↑/↓. A disabled object
                            stays in the project but not in the model or the view.
                        </p>
                    </section>
                {/if}
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    {space}
                    center={space ? null : local && middle(local)}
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
                    {@render order({ kind: 'group', id: target.id })}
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
                    {space}
                    center={space ? null : inside && middle(inside)}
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
