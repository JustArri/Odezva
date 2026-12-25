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
    import Help from './Help.svelte';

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

    /** Turns a face's automatic padding on, or off at the length it came to. */
    function setAuto(face: FaceKey, on: boolean) {
        const info = domain.padding[face]!;
        const value = info.value.kind === 'value' ? info.value.value : 0;
        return setPadding(face, on ? 'auto' : String(Number(value.toPrecision(4))));
    }

    /** The domain's extent along each axis, and the geometry's inside it. */
    const rows = $derived.by(() => {
        type Row = { axis: string; min: number; max: number; inner: [number, number] };
        if (plane)
            return (['x', 'z'] as const).map(
                (axis): Row => ({
                    axis,
                    min: plane.outer[axis][0],
                    max: plane.outer[axis][1],
                    inner: plane.box[axis]
                })
            );
        if (space)
            return ['x', 'y', 'z'].map(
                (axis, i): Row => ({
                    axis,
                    min: space.outer.min[i],
                    max: space.outer.max[i],
                    inner: [space.box.min[i], space.box.max[i]]
                })
            );
        if (extent)
            return [
                {
                    axis: 'z',
                    min: extent.start,
                    max: extent.end,
                    inner: [extent.box.start, extent.box.end]
                } satisfies Row
            ];
        return null;
    });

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
                <div class="flex items-center gap-1.5">
                    <h2 class="text-base font-semibold">Domain</h2>
                    <Help title="Domain">
                        <p>
                            {solid
                                ? '3D in x, y and z.'
                                : flat
                                  ? '2D in the x–z plane, uniform along y.'
                                  : '1D along z.'}
                        </p>
                        <p>
                            The domain spans the geometry plus the padding on each side; the
                            background fills everything the objects leave.
                        </p>
                    </Help>
                </div>
                {#if rows}
                    <table class="mt-3 w-fit text-xs tabular-nums">
                        <thead>
                            <tr class="text-muted text-left">
                                <th class="pr-6 font-normal">Axis</th>
                                <th class="pr-6 text-right font-normal">Min, {unit}</th>
                                <th class="pr-6 text-right font-normal">Max, {unit}</th>
                                <th class="pr-6 text-right font-normal">Size, {unit}</th>
                                <th class="text-right font-normal">Geometry, {unit}</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each rows as row (row.axis)}
                                <tr class="border-line border-t">
                                    <td class="py-1 pr-6">{row.axis}</td>
                                    <td class="py-1 pr-6 text-right">{formatNumber(row.min)}</td>
                                    <td class="py-1 pr-6 text-right">{formatNumber(row.max)}</td>
                                    <td class="py-1 pr-6 text-right">
                                        {formatNumber(row.max - row.min)}
                                    </td>
                                    <td class="text-muted py-1 text-right">
                                        {span([row.inner[0], row.inner[1]])}
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                {:else}
                    <p class="text-warn mt-3">
                        No extent yet: add an object to give the domain a size.
                    </p>
                {/if}
                {#if error}
                    <p class="text-danger mt-2 text-xs">{error}</p>
                {/if}
            </section>

            <section class="grid gap-3">
                <h3 class="font-semibold">Background</h3>
                <!-- The material's color, as a dot inside the select. -->
                <div class="relative w-fit">
                    <span
                        class="pointer-events-none absolute top-1/2 left-2.5 size-2.5 -translate-y-1/2 rounded-full ring-1 ring-black/25"
                        style:background={cssColor(background)}
                        aria-hidden="true">
                    </span>
                    <select
                        class={[select, 'pl-7']}
                        aria-label="Background material"
                        value={domain.background}
                        onchange={(event) =>
                            patch({ background: Number(event.currentTarget.value) })}>
                        {#each details.materials as material (material.id)}
                            <option value={material.id}>{material.name}</option>
                        {/each}
                    </select>
                </div>
            </section>

            <!-- Two faces a row where they fit, one in the narrow pane beside the canvas. -->
            <section class="@container grid gap-3">
                <h3 class="font-semibold">Faces</h3>
                <div class="grid gap-3 @md:grid-cols-2">
                    {#each faces as face (face.key)}
                        {@const padding = domain.padding[face.key]!}
                        {@const auto = padding.expression === 'auto'}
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
                            {#if auto}
                                <div class="flex min-w-0 flex-col gap-1">
                                    <span class="label">Padding</span>
                                    <span
                                        class="text-muted text-xs"
                                        title="An eighth of the wavelength in vacuum at the middle of the frequencies of interest">
                                        {#if padding.value.kind === 'value'}
                                            {formatNumber(padding.value.value)}
                                            {unit}, λ/8 at the band's middle
                                        {:else if padding.value.kind === 'error'}
                                            <span class="text-danger">{padding.value.message}</span>
                                        {/if}
                                    </span>
                                </div>
                            {:else}
                                <ExprInput
                                    label="Padding"
                                    {unit}
                                    info={padding}
                                    commit={(expression) => setPadding(face.key, expression)} />
                            {/if}
                            <label class="flex items-center gap-2 text-xs">
                                <input
                                    type="checkbox"
                                    checked={auto}
                                    onchange={(event) =>
                                        setAuto(face.key, event.currentTarget.checked)} />
                                Automatic padding
                            </label>
                        </div>
                    {/each}
                </div>
            </section>
        </div>
    </div>
</div>
