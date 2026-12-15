<script lang="ts">
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { ObjectInfo, ObjectPatch } from '$lib/generated/editor/models';
    import { appendObject, confirmDeleteObject } from '$lib/objects';
    import { interval, zRange } from '$lib/geometry';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { cssColor } from '$lib/materials';
    import { formatNumber, lengthUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const objects = $derived(details.geometry);
    const object = $derived(objects.find((entry) => entry.id === selectedId()) ?? null);
    const unit = $derived(lengthUnits[details.units.length]);
    const materialOf = (id: number) => details.materials.find((material) => material.id === id);
    let error = $state<string | null>(null);

    async function add() {
        error = null;
        try {
            await select(store.id, 'geometry', await appendObject(store, details));
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const patch = (id: number, fields: ObjectPatch) => edits.objects.update(store, id, fields);

    async function apply(target: ObjectInfo, fields: ObjectPatch) {
        error = null;
        try {
            await patch(target.id, fields);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function remove(target: ObjectInfo) {
        error = null;
        try {
            if (await confirmDeleteObject(store, target)) await select(store.id, 'geometry', null);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function bounds(target: ObjectInfo): string {
        const { start, end } = zRange(target.shape);
        if (start.value.kind !== 'value' || end.value.kind !== 'value') return 'invalid bounds';
        return `${formatNumber(start.value.value)} … ${formatNumber(end.value.value)} ${unit}`;
    }
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Geometry"
        items={objects}
        selected={object?.id ?? null}
        select={(id) => select(store.id, 'geometry', id)}
        {add}
        addLabel="New"
        empty="No objects: the domain has no size yet.">
        {#snippet row(entry)}
            {@const material = materialOf(entry.material)}
            <div class="flex items-center gap-2">
                <span
                    class="border-line-strong size-3 shrink-0 rounded-sm border"
                    style:background={cssColor(material?.color)}>
                </span>
                <span class="truncate" class:text-muted={!entry.enabled}>{entry.name}</span>
                {#if !entry.enabled}
                    <span class="text-muted ml-auto text-xs">disabled</span>
                {/if}
            </div>
            <div class="text-muted truncate pl-5 text-xs tabular-nums">
                {material?.name ?? '?'} · {bounds(entry)}
            </div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if object}
            {@const target = object}
            {@const range = zRange(object.shape)}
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
                                apply(target, { material: Number(event.currentTarget.value) })}>
                            {#each details.materials as material (material.id)}
                                <option value={material.id}>{material.name}</option>
                            {/each}
                        </select>
                    </label>
                    <label class="flex h-8 items-center gap-2">
                        <input
                            type="checkbox"
                            checked={target.enabled}
                            onchange={(event) =>
                                apply(target, { enabled: event.currentTarget.checked })} />
                        <span>Enabled</span>
                    </label>
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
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
                        Bounds must be constant. Overlapping objects are reported as a model issue.
                        A disabled object stays in the project but not in the model or the view.
                    </p>
                </section>
            </div>
        {:else}
            <p class="text-muted p-5">Select an object, or create one.</p>
        {/if}
    </div>
</div>
