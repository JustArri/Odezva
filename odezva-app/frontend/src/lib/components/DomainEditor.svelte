<script lang="ts">
    import * as api from '$lib/generated/api';
    import { errorMessage } from '$lib/api/fetch';
    import type { Boundary, DomainPatch, FacesBoundary } from '$lib/generated/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { domainExtent } from '$lib/geometry';
    import { lengthUnits, formatNumber } from '$lib/units';
    import { cssColor } from '$lib/materials';
    import ExprInput from './ExprInput.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const domain = $derived(details.domain);
    const unit = $derived(lengthUnits[details.units.length]);
    const extent = $derived(domainExtent(details));
    const background = $derived(details.materials.find((m) => m.id === domain.background));
    let error = $state<string | null>(null);

    async function patch(fields: DomainPatch) {
        error = null;
        try {
            await api.updateDomain(store.id, fields);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const faces = [
        { key: 'z_min', label: 'z min' },
        { key: 'z_max', label: 'z max' }
    ] as const;

    const boundaries: Record<Boundary, string> = {
        open: 'Open (absorbing)',
        electric: 'Electric wall (PEC)',
        magnetic: 'Magnetic wall (PMC)',
        periodic: 'Periodic'
    };

    function setBoundary(face: keyof FacesBoundary, value: Boundary) {
        const next = { ...domain.boundaries, [face]: value };
        // Periodic faces come in pairs.
        if (value === 'periodic') {
            next.z_min = 'periodic';
            next.z_max = 'periodic';
        } else if (domain.boundaries[face] === 'periodic') {
            next[face === 'z_min' ? 'z_max' : 'z_min'] = value;
        }
        return patch({ boundaries: next });
    }

    const select =
        'rounded border border-line bg-raised px-2 py-1 outline-none focus:border-accent';
</script>

<div class="grid max-w-3xl gap-8 p-6">
    <section>
        <h2 class="text-base font-semibold">Domain</h2>
        <p class="text-muted mt-1">
            1D along z. The domain spans the objects plus the padding on each side; the background
            fills everything the objects leave.
        </p>
        <p class="mt-3">
            {#if extent}
                Extent <span class="font-mono tabular-nums">
                    {formatNumber(extent.start)} … {formatNumber(extent.end)}
                    {unit}
                </span>
                <span class="text-muted">
                    ({formatNumber(extent.end - extent.start)}
                    {unit}; objects {formatNumber(extent.box.start)} … {formatNumber(
                        extent.box.end
                    )}
                    {unit})
                </span>
            {:else}
                <span class="text-warn">
                    No extent yet: add an object to give the domain a size.
                </span>
            {/if}
        </p>
        {#if error}
            <p class="text-danger mt-2 text-xs">{error}</p>
        {/if}
    </section>

    <section class="grid gap-3">
        <h3 class="font-semibold">Background</h3>
        <label class="flex items-center gap-2">
            <span
                class="border-line-strong size-4 rounded-sm border"
                style:background={cssColor(background?.color)}>
            </span>
            <select
                class={select}
                aria-label="Background material"
                value={domain.background}
                onchange={(event) => patch({ background: Number(event.currentTarget.value) })}>
                {#each details.materials as material (material.id)}
                    <option value={material.id}>{material.name}</option>
                {/each}
            </select>
        </label>
    </section>

    <section class="grid gap-3">
        <h3 class="font-semibold">Faces</h3>
        <div class="grid grid-cols-2 gap-x-6 gap-y-3">
            {#each faces as face (face.key)}
                <div class="border-line grid gap-3 rounded border p-3">
                    <span class="text-muted text-xs font-medium tracking-wide uppercase">
                        {face.label}
                    </span>
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Boundary</span>
                        <select
                            class={select}
                            value={domain.boundaries[face.key]}
                            onchange={(event) =>
                                setBoundary(face.key, event.currentTarget.value as Boundary)}>
                            {#each Object.entries(boundaries) as [value, label] (value)}
                                <option {value}>{label}</option>
                            {/each}
                        </select>
                    </label>
                    <ExprInput
                        label="Padding"
                        {unit}
                        info={domain.padding[face.key]}
                        commit={(expression) =>
                            api.updateDomain(store.id, {
                                padding: {
                                    z_min: domain.padding.z_min.expression,
                                    z_max: domain.padding.z_max.expression,
                                    [face.key]: expression
                                }
                            })} />
                </div>
            {/each}
        </div>
    </section>
</div>
