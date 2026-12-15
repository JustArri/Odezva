<script lang="ts">
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { ObjectInfo, ObjectPatch } from '$lib/generated/models';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { cssColor, freshName } from '$lib/materials';
    import { objectSpans } from '$lib/geometry';
    import { formatNumber, lengthUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const objects = $derived(details.objects);
    const object = $derived(objects.find((entry) => entry.id === selectedId()) ?? null);
    const unit = $derived(lengthUnits[details.units.length]);
    const materialOf = (id: number) => details.materials.find((material) => material.id === id);
    let error = $state<string | null>(null);

    /** A material for a new object: the last non-built-in one, else PEC. */
    function defaultMaterial(): number {
        const own = details.materials.filter((material) => !material.builtin);
        const pick =
            own.at(-1) ??
            details.materials.find((material) => material.builtin === 'pec') ??
            details.materials[0];
        return pick.id;
    }

    async function add() {
        error = null;
        // After the last object, as wide as it, or 10 units from 0.
        const spans = objectSpans(details);
        const last = spans.reduce<(typeof spans)[number] | null>(
            (best, span) => (!best || span.end > best.end ? span : best),
            null
        );
        const start = last ? last.end : 0;
        const width = last ? last.end - last.start : 10;
        try {
            const created = ok(
                await api.createObject(store.id, {
                    name: freshName('object', objects),
                    material: defaultMaterial(),
                    shape: {
                        type: 'interval',
                        start: formatNumber(start),
                        end: formatNumber(start + width)
                    }
                })
            );
            await select(store.id, 'objects', created.data.id);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const patch = (id: number, fields: ObjectPatch) => api.updateObject(store.id, id, fields);

    async function setMaterial(target: ObjectInfo, material: number) {
        error = null;
        try {
            await patch(target.id, { material });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function remove(target: ObjectInfo) {
        const answer = await ask(`Delete object ‘${target.name}’?`, 'This cannot be undone.', [
            { label: 'Delete', value: 'delete', tone: 'danger' }
        ]);
        if (answer !== 'delete') return;
        error = null;
        try {
            await api.deleteObject(store.id, target.id);
            await select(store.id, 'objects', null);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function bounds(target: ObjectInfo): string {
        const { start, end } = target.shape;
        if (start.value.kind !== 'value' || end.value.kind !== 'value') return 'invalid bounds';
        return `${formatNumber(start.value.value)} … ${formatNumber(end.value.value)} ${unit}`;
    }
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Objects"
        items={objects}
        selected={object?.id ?? null}
        select={(id) => select(store.id, 'objects', id)}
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
                <span class="truncate">{entry.name}</span>
            </div>
            <div class="text-muted truncate pl-5 text-xs tabular-nums">
                {material?.name ?? '?'} · {bounds(entry)}
            </div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if object}
            {@const target = object}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex items-end gap-3">
                    <div class="flex flex-1 flex-col gap-1">
                        <span class="text-muted text-xs">Name</span>
                        <TextCell
                            boxed
                            label="Object name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Material</span>
                        <select
                            class="border-line bg-raised focus:border-accent rounded border px-2 py-1 outline-none"
                            value={target.material}
                            onchange={(event) =>
                                setMaterial(target, Number(event.currentTarget.value))}>
                            {#each details.materials as material (material.id)}
                                <option value={material.id}>{material.name}</option>
                            {/each}
                        </select>
                    </label>
                    <button
                        type="button"
                        class="text-danger hover:bg-danger-soft rounded px-2.5 py-1"
                        onclick={() => remove(target)}>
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
                            info={target.shape.start}
                            commit={(start) =>
                                patch(target.id, {
                                    shape: {
                                        type: 'interval',
                                        start,
                                        end: target.shape.end.expression
                                    }
                                })} />
                        <ExprInput
                            label="End"
                            {unit}
                            info={target.shape.end}
                            commit={(end) =>
                                patch(target.id, {
                                    shape: {
                                        type: 'interval',
                                        start: target.shape.start.expression,
                                        end
                                    }
                                })} />
                    </div>
                    <p class="text-muted text-xs">
                        Bounds must be constant. Overlapping objects are reported as a model issue.
                    </p>
                </section>
            </div>
        {:else}
            <p class="text-muted p-5">Select an object, or create one.</p>
        {/if}
    </div>
</div>
