<script lang="ts">
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formPane, formWidth, workspaceCanvas } from '$lib/state/workspace';
    import PaneResizer from './PaneResizer.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { Boundary, DomainPatch, FacesBoundary } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { domainExtent } from '$lib/geometry';
    import { extent2d } from '$lib/shapes';
    import { extent3d } from '$lib/solids';
    import { lengthUnits, formatNumber } from '$lib/units';
    import { cssColor } from '$lib/materials';
    import ExprInput from './ExprInput.svelte';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();

    const details = $derived(store.details!);
    const domain = $derived(details.domain);
    const unit = $derived(lengthUnits[details.units.length]);
    const flat = $derived(domain.dimension === 'two');
    const solid = $derived(domain.dimension === 'three');
    const extent = $derived(flat || solid ? null : domainExtent(details));
    const plane = $derived(flat ? extent2d(details) : null);
    const space = $derived(solid ? extent3d(details) : null);
    const background = $derived(details.materials.find((m) => m.id === domain.background));
    let error = $state<string | null>(null);

    async function patch(fields: DomainPatch) {
        error = null;
        try {
            await edits.updateDomain(store, fields);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    type FaceKey = keyof FacesBoundary;
    const allFaces = [
        { key: 'x_min', label: 'x min' },
        { key: 'x_max', label: 'x max' },
        { key: 'y_min', label: 'y min' },
        { key: 'y_max', label: 'y max' },
        { key: 'z_min', label: 'z min' },
        { key: 'z_max', label: 'z max' }
    ] as const;
    // 1D projects have z faces, 2D ones x and z, 3D ones all six.
    const faces = $derived(
        allFaces.filter(
            (face) => solid || face.key.startsWith('z') || (flat && face.key.startsWith('x'))
        )
    );
    const partner: Record<FaceKey, FaceKey> = {
        x_min: 'x_max',
        x_max: 'x_min',
        y_min: 'y_max',
        y_max: 'y_min',
        z_min: 'z_max',
        z_max: 'z_min'
    };

    const boundaries: Record<Boundary, string> = {
        open: 'Open (absorbing)',
        electric: 'Electric wall (PEC)',
        magnetic: 'Magnetic wall (PMC)',
        periodic: 'Periodic'
    };

    function setBoundary(face: FaceKey, value: Boundary) {
        const next = { ...domain.boundaries, [face]: value };
        // Periodic faces come in pairs along an axis.
        if (value === 'periodic') next[partner[face]] = 'periodic';
        else if (domain.boundaries[face] === 'periodic') next[partner[face]] = value;
        return patch({ boundaries: next });
    }

    function setPadding(face: FaceKey, expression: string) {
        const padding = Object.fromEntries(
            Object.entries(domain.padding).map(([key, info]) => [key, info?.expression])
        ) as Record<FaceKey, string>;
        padding[face] = expression;
        return edits.updateDomain(store, { padding });
    }

    const span = (range: [number, number]) =>
        `${formatNumber(range[0])} … ${formatNumber(range[1])}`;

    const select = 'control';
</script>

<div class="flex h-full min-h-0">
    <WorkspaceCanvas />
    {#if canvas()}
        <PaneResizer pane="form" />
    {/if}
    <div class={formPane(canvas())} style:width={formWidth(canvas())}>
        <div class="grid max-w-3xl gap-8 p-6">
            <section>
                <h2 class="text-base font-semibold">Domain</h2>
                <p class="text-muted mt-1">
                    {solid
                        ? '3D in x, y and z.'
                        : flat
                          ? '2D in the x–z plane, uniform along y.'
                          : '1D along z.'} The domain spans the geometry plus the padding on each side;
                    the background fills everything the objects leave.
                </p>
                <p class="mt-3">
                    {#if plane}
                        Extent <span class="font-mono tabular-nums">
                            x {span(plane.outer.x)}, z {span(plane.outer.z)}
                            {unit}
                        </span>
                        <span class="text-muted">
                            ({formatNumber(plane.outer.x[1] - plane.outer.x[0])} × {formatNumber(
                                plane.outer.z[1] - plane.outer.z[0]
                            )}
                            {unit})
                        </span>
                    {:else if space}
                        {@const size = [0, 1, 2].map(
                            (i) => space.outer.max[i] - space.outer.min[i]
                        )}
                        Extent
                        <span class="font-mono tabular-nums">
                            {['x', 'y', 'z']
                                .map(
                                    (axis, i) =>
                                        `${axis} ${span([space.outer.min[i], space.outer.max[i]])}`
                                )
                                .join(', ')}
                            {unit}
                        </span>
                        <span class="text-muted">
                            ({size.map((length) => formatNumber(length)).join(' × ')}
                            {unit})
                        </span>
                    {:else if extent}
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
                        style:background={cssColor(background)}>
                    </span>
                    <select
                        class={select}
                        aria-label="Background material"
                        value={domain.background}
                        onchange={(event) =>
                            patch({ background: Number(event.currentTarget.value) })}>
                        {#each details.materials as material (material.id)}
                            <option value={material.id}>{material.name}</option>
                        {/each}
                    </select>
                </label>
            </section>

            <!-- Two faces a row where they fit, one in the narrow pane beside the canvas. -->
            <section class="@container grid gap-3">
                <h3 class="font-semibold">Faces</h3>
                <div class="grid gap-3 @md:grid-cols-2">
                    {#each faces as face (face.key)}
                        <div
                            class="border-line grid min-w-0 grid-cols-[minmax(0,1fr)] gap-3 rounded-lg border p-3">
                            <span class="eyebrow">
                                {face.label}
                            </span>
                            <label class="flex min-w-0 flex-col gap-1">
                                <span class="label">Boundary</span>
                                <select
                                    class="{select} w-full min-w-0"
                                    value={domain.boundaries[face.key]}
                                    onchange={(event) =>
                                        setBoundary(
                                            face.key,
                                            event.currentTarget.value as Boundary
                                        )}>
                                    {#each Object.entries(boundaries) as [value, label] (value)}
                                        <option {value}>{label}</option>
                                    {/each}
                                </select>
                            </label>
                            <ExprInput
                                label="Padding"
                                {unit}
                                info={domain.padding[face.key]!}
                                commit={(expression) => setPadding(face.key, expression)} />
                        </div>
                    {/each}
                </div>
            </section>
        </div>
    </div>
</div>
