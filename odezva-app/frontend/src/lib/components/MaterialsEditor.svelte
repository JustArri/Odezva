<script lang="ts">
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { MaterialInfo, MaterialKindString, MaterialPatch } from '$lib/generated/models';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import {
        cssColor,
        freshName,
        hexColor,
        kindSource,
        paletteColor,
        parseHex,
        summarize
    } from '$lib/materials';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';
    import DispersionTerms from './DispersionTerms.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const materials = $derived(details.materials);
    const material = $derived(materials.find((entry) => entry.id === selectedId()) ?? null);
    let error = $state<string | null>(null);

    const users = $derived.by(() => {
        if (!material) return [];
        const list = details.objects
            .filter((object) => object.material === material.id)
            .map((object) => object.name);
        if (details.domain.background === material.id) list.unshift('domain background');
        return list;
    });

    async function add() {
        error = null;
        try {
            const created = ok(
                await api.createMaterial(store.id, {
                    name: freshName('material', materials),
                    color: paletteColor(materials.length),
                    kind: { type: 'normal', epsilon_r: '1', mu_r: '1', sigma: '0', sigma_m: '0' }
                })
            );
            await select(store.id, 'materials', created.data.id);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const patch = (id: number, fields: MaterialPatch) => api.updateMaterial(store.id, id, fields);

    /** Sends the kind with one change applied to its sources. */
    function patchKind(
        target: MaterialInfo,
        change: (kind: MaterialKindString & { type: 'normal' }) => void
    ) {
        const kind = kindSource(target.kind);
        if (kind.type !== 'normal') throw new Error('PEC has no properties');
        change(kind);
        return patch(target.id, { kind });
    }

    async function setType(target: MaterialInfo, type: 'normal' | 'pec') {
        error = null;
        try {
            await patch(target.id, {
                kind:
                    type === 'pec'
                        ? { type: 'pec' }
                        : { type: 'normal', epsilon_r: '1', mu_r: '1', sigma: '0', sigma_m: '0' }
            });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function setColor(target: MaterialInfo, hex: string) {
        error = null;
        try {
            await patch(target.id, { color: parseHex(hex, target.color.a ?? 255) });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function remove(target: MaterialInfo) {
        const answer = await ask(`Delete material ‘${target.name}’?`, 'This cannot be undone.', [
            { label: 'Delete', value: 'delete', tone: 'danger' }
        ]);
        if (answer !== 'delete') return;
        error = null;
        try {
            await api.deleteMaterial(store.id, target.id);
            await select(store.id, 'materials', null);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const properties = [
        { key: 'epsilon_r', label: 'Relative permittivity εr', unit: '' },
        { key: 'mu_r', label: 'Relative permeability μr', unit: '' },
        { key: 'sigma', label: 'Conductivity σ', unit: 'S/m' },
        { key: 'sigma_m', label: 'Magnetic conductivity σm', unit: 'Ω/m' }
    ] as const;
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Materials"
        items={materials}
        selected={material?.id ?? null}
        select={(id) => select(store.id, 'materials', id)}
        {add}
        addLabel="New">
        {#snippet row(entry)}
            <div class="flex items-center gap-2">
                <span
                    class="border-line-strong size-3 shrink-0 rounded-sm border"
                    style:background={cssColor(entry.color)}>
                </span>
                <span class="truncate">{entry.name}</span>
                {#if entry.builtin}
                    <span class="text-faint ml-auto text-[10px] tracking-wide uppercase">
                        built-in
                    </span>
                {/if}
            </div>
            <div class="text-muted truncate pl-5 text-xs">{summarize(entry)}</div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if material}
            {@const target = material}
            <div class="grid max-w-3xl gap-5 p-5">
                <div class="flex items-end gap-3">
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Colour</span>
                        <input
                            type="color"
                            class="border-line bg-raised h-8 w-10 cursor-pointer rounded border"
                            value={hexColor(target.color)}
                            onchange={(event) => setColor(target, event.currentTarget.value)} />
                    </label>
                    <div class="flex flex-1 flex-col gap-1">
                        <span class="text-muted text-xs">Name</span>
                        <TextCell
                            boxed
                            label="Material name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    {#if !target.builtin}
                        <label class="flex flex-col gap-1">
                            <span class="text-muted text-xs">Type</span>
                            <select
                                class="border-line bg-raised focus:border-accent rounded border px-2 py-1 outline-none"
                                value={target.kind.type}
                                onchange={(event) =>
                                    setType(target, event.currentTarget.value as 'normal' | 'pec')}>
                                <option value="normal">Dielectric / magnetic</option>
                                <option value="pec">Perfect electric conductor</option>
                            </select>
                        </label>
                    {/if}
                    <button
                        type="button"
                        class="text-danger hover:bg-danger-soft rounded px-2.5 py-1 disabled:opacity-40"
                        disabled={!!target.builtin || users.length > 0}
                        title={target.builtin
                            ? 'Built-in materials cannot be deleted'
                            : users.length
                              ? `Used by ${users.join(', ')}`
                              : undefined}
                        onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>

                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                {#if target.builtin}
                    <p class="text-muted">
                        A built-in material: only its name and colour can change.
                    </p>
                {/if}

                {#if target.kind.type === 'pec'}
                    <p class="text-muted">
                        A perfect electric conductor: the tangential electric field is zero inside
                        it.
                    </p>
                {:else if !target.builtin}
                    {@const kind = target.kind}
                    <section class="grid gap-3">
                        <p class="text-muted">
                            Properties may vary with <code class="font-mono">$t</code>
                            and
                            <code class="font-mono">$z</code>
                            . With dispersion terms, εr and μr are the values at infinite frequency.
                        </p>
                        <div class="grid grid-cols-2 gap-3">
                            {#each properties as property (property.key)}
                                <ExprInput
                                    label={property.label}
                                    unit={property.unit}
                                    info={kind[property.key]}
                                    commit={(expression) =>
                                        patchKind(target, (source) => {
                                            source[property.key] = expression;
                                        })} />
                            {/each}
                        </div>
                    </section>
                    <DispersionTerms
                        title="Electric dispersion"
                        terms={kind.electric_dispersion ?? []}
                        units={details.units}
                        commit={(terms) =>
                            patchKind(target, (source) => {
                                source.electric_dispersion = terms;
                            })} />
                    <DispersionTerms
                        title="Magnetic dispersion"
                        terms={kind.magnetic_dispersion ?? []}
                        units={details.units}
                        commit={(terms) =>
                            patchKind(target, (source) => {
                                source.magnetic_dispersion = terms;
                            })} />
                {/if}

                {#if users.length}
                    <p class="text-muted text-xs">Used by {users.join(', ')}.</p>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a material, or create one.</p>
        {/if}
    </div>
</div>
