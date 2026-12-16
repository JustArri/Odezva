<script lang="ts">
    import { page } from '$app/state';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import type { Boundary, Face } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import { appendObject, confirmDeleteObject } from '$lib/objects';
    import { cssColor } from '$lib/materials';
    import { constant, ticks } from '$lib/geometry';
    import { drawOrder, extent2d, outline, outlinePath, type Bounds } from '$lib/shapes';
    import { formatNumber, lengthUnits } from '$lib/units';
    import { select, selectedId } from '$lib/selection';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const unit = $derived(lengthUnits[details.units.length]);
    const section = $derived(page.params.section);
    const selected = $derived(section === 'geometry' ? selectedId() : null);
    const selectedExcitation = $derived(section === 'excitations' ? selectedId() : null);
    const background = $derived(details.materials.find((m) => m.id === details.domain.background));
    const extent = $derived(extent2d(details));
    const objects = $derived(
        drawOrder(details).map((object) => {
            const form = outline(object.shape);
            return {
                ...object,
                path: form ? outlinePath(form) : null,
                material: details.materials.find((m) => m.id === object.material)
            };
        })
    );
    const selectedObject = $derived(details.geometry.find((object) => object.id === selected));

    let width = $state(800);
    const height = 260;
    const margin = { left: 44, right: 40, top: 14, bottom: 26 };
    let error = $state<string | null>(null);

    /** Project units to pixels: equal scales on both axes, z up. */
    const view = $derived.by(() => {
        if (!extent) return null;
        const { x, z } = extent.outer;
        const plotW = Math.max(1, width - margin.left - margin.right);
        const plotH = height - margin.top - margin.bottom;
        const scale = Math.min(plotW / (x[1] - x[0] || 1), plotH / (z[1] - z[0] || 1));
        // Centered in the plot.
        const left = margin.left + (plotW - (x[1] - x[0]) * scale) / 2;
        const top = margin.top + (plotH - (z[1] - z[0]) * scale) / 2;
        return {
            scale,
            px: (value: number) => left + (value - x[0]) * scale,
            pz: (value: number) => top + (z[1] - value) * scale,
            // Paths are drawn with z negated, so this maps them.
            transform: `translate(${left - x[0] * scale} ${top + z[1] * scale}) scale(${scale})`
        };
    });

    const faceStyles: Record<Boundary, { label: string; style: string }> = {
        open: { label: 'open', style: 'stroke-muted [stroke-dasharray:3_3]' },
        electric: { label: 'PEC', style: 'stroke-fg [stroke-width:3]' },
        magnetic: { label: 'PMC', style: 'stroke-accent [stroke-width:3]' },
        periodic: { label: 'periodic', style: 'stroke-ok [stroke-dasharray:6_2]' }
    };

    /** Each face as a line, in pixels. */
    function faceLine(face: Face, outer: Bounds) {
        if (!view) return null;
        const [x0, x1] = outer.x.map(view.px);
        const [z0, z1] = outer.z.map(view.pz);
        return {
            x_min: { x1: x0, y1: z0, x2: x0, y2: z1 },
            x_max: { x1: x1, y1: z0, x2: x1, y2: z1 },
            z_min: { x1: x0, y1: z0, x2: x1, y2: z0 },
            z_max: { x1: x0, y1: z1, x2: x1, y2: z1 }
        }[face];
    }

    const faceKeys: Face[] = ['x_min', 'x_max', 'z_min', 'z_max'];

    type Source =
        | { id: number; name: string; port: true; x: number; y: number }
        | { id: number; name: string; port: false; x1: number; y1: number; x2: number; y2: number };

    /** Ports on their faces, and plane waves as arrows along their direction. */
    const sources = $derived.by((): Source[] => {
        if (!extent || !view) return [];
        const { x, z } = extent.outer;
        const center = [(x[0] + x[1]) / 2, (z[0] + z[1]) / 2];
        return details.excitations.flatMap((excitation, index): Source[] => {
            const kind = excitation.kind;
            if (kind.type === 'waveguide_port') {
                const line = faceLine(kind.face, extent.outer)!;
                return [
                    {
                        id: excitation.id,
                        name: excitation.name,
                        port: true as const,
                        x: (line.x1 + line.x2) / 2,
                        y: (line.y1 + line.y2) / 2
                    }
                ];
            }
            if (kind.type !== 'plane_wave') return [];
            const theta = constant(kind.direction.theta.value);
            const phi = constant(kind.direction.phi.value);
            if (theta == null || phi == null) return [];
            const [t, p] = [(theta * Math.PI) / 180, (phi * Math.PI) / 180];
            const [kx, kz] = [Math.sin(t) * Math.cos(p), Math.cos(t)];
            // From behind the center, against its direction; stacked a little.
            const length = 36;
            const [cx, cz] = [view.px(center[0]), view.pz(center[1])];
            const shift = index * 10;
            return [
                {
                    id: excitation.id,
                    name: excitation.name,
                    port: false as const,
                    x1: cx - kx * length + shift,
                    y1: cz + kz * length,
                    x2: cx + kx * length * 0.2 + shift,
                    y2: cz - kz * length * 0.2
                }
            ];
        });
    });

    async function addObject() {
        error = null;
        try {
            await select(store.id, 'geometry', await appendObject(store, details));
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function removeObject(id: number) {
        const target = details.geometry.find((object) => object.id === id);
        if (!target) return;
        error = null;
        try {
            if (await confirmDeleteObject(store, target)) await select(store.id, 'geometry', null);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<div class="border-line bg-inset relative shrink-0 border-b select-none" bind:clientWidth={width}>
    {#if !extent || !view}
        <div class="text-faint flex h-28 items-center justify-center text-xs">
            {details.geometry.some((object) => object.enabled)
                ? 'The objects have no constant size yet: see the model issues.'
                : 'Add an object (+) to give the domain a size.'}
        </div>
    {:else}
        <svg {width} {height} class="block" role="img" aria-label="Geometry in the x–z plane">
            <defs>
                <marker
                    id="wave-arrow"
                    viewBox="0 0 8 8"
                    refX="7"
                    refY="4"
                    markerWidth="7"
                    markerHeight="7"
                    orient="auto-start-reverse">
                    <path d="M0 0 L8 4 L0 8 Z" class="fill-accent" />
                </marker>
            </defs>

            <!-- The domain, filled with the background. -->
            <rect
                role="button"
                tabindex="-1"
                aria-label="Domain"
                class="cursor-pointer outline-none"
                x={view.px(extent.outer.x[0])}
                y={view.pz(extent.outer.z[1])}
                width={(extent.outer.x[1] - extent.outer.x[0]) * view.scale}
                height={(extent.outer.z[1] - extent.outer.z[0]) * view.scale}
                fill={cssColor(background, 0.25)}
                onclick={() => select(store.id, 'domain', null)}
                onkeydown={() => {}} />
            <!-- The objects' bounding box, inside the padding. -->
            <rect
                x={view.px(extent.box.x[0])}
                y={view.pz(extent.box.z[1])}
                width={(extent.box.x[1] - extent.box.x[0]) * view.scale}
                height={(extent.box.z[1] - extent.box.z[0]) * view.scale}
                fill="none"
                class="stroke-line [stroke-dasharray:2_3]"
                pointer-events="none" />

            <!-- Later objects win, so they are drawn on top. -->
            <g transform={view.transform}>
                {#each objects as object (object.id)}
                    {#if object.path}
                        <path
                            role="button"
                            tabindex="-1"
                            aria-label="Object {object.name}"
                            d={object.path}
                            fill-rule="evenodd"
                            fill={cssColor(object.material, 0.8)}
                            vector-effect="non-scaling-stroke"
                            class={[
                                'cursor-pointer outline-none',
                                object.id === selected ? 'stroke-accent' : 'stroke-line-strong'
                            ]}
                            stroke-width={object.id === selected ? 2.5 : 1}
                            onclick={() => select(store.id, 'geometry', object.id)}
                            onkeydown={(event) => {
                                if (event.key === 'Delete' || event.key === 'Backspace') {
                                    event.preventDefault();
                                    removeObject(object.id);
                                }
                            }}>
                            <title>
                                {`${object.name} · ${object.material?.name ?? '?'}${object.priority ? ` · priority ${object.priority}` : ''}`}
                            </title>
                        </path>
                    {/if}
                {/each}
            </g>

            {#each faceKeys as face (face)}
                {@const line = faceLine(face, extent.outer)!}
                {@const boundary = details.domain.boundaries[face] ?? 'open'}
                <line {...line} class={faceStyles[boundary].style} pointer-events="none">
                    <title>{face.replace('_', ' ')}: {faceStyles[boundary].label}</title>
                </line>
            {/each}

            {#each sources as source (source.id)}
                <g
                    role="button"
                    tabindex="-1"
                    aria-label="Excitation {source.name}"
                    class="cursor-pointer outline-none"
                    onclick={() => select(store.id, 'excitations', source.id)}
                    onkeydown={() => {}}>
                    {#if source.port}
                        <circle
                            cx={source.x}
                            cy={source.y}
                            r="5"
                            class={source.id === selectedExcitation
                                ? 'fill-accent stroke-accent'
                                : 'fill-panel stroke-accent'}
                            stroke-width="1.5" />
                        <text x={source.x + 8} y={source.y - 6} class="fill-accent text-[11px]">
                            {source.name}
                        </text>
                    {:else}
                        <line
                            x1={source.x1}
                            y1={source.y1}
                            x2={source.x2}
                            y2={source.y2}
                            class="stroke-accent"
                            stroke-width={source.id === selectedExcitation ? 3 : 2}
                            marker-end="url(#wave-arrow)" />
                        <text x={source.x1 + 4} y={source.y1 - 4} class="fill-accent text-[11px]">
                            {source.name}
                        </text>
                    {/if}
                    <title>{source.name}</title>
                </g>
            {/each}

            <!-- Axes: x along the bottom, z up the left. -->
            {#each ticks(extent.outer.x[0], extent.outer.x[1]) as tick (tick)}
                <text
                    x={view.px(tick)}
                    y={view.pz(extent.outer.z[0]) + 14}
                    text-anchor="middle"
                    class="fill-muted text-[10px] tabular-nums">
                    {formatNumber(tick)}
                </text>
            {/each}
            {#each ticks(extent.outer.z[0], extent.outer.z[1], 4) as tick (tick)}
                <text
                    x={view.px(extent.outer.x[0]) - 5}
                    y={view.pz(tick) + 3}
                    text-anchor="end"
                    class="fill-muted text-[10px] tabular-nums">
                    {formatNumber(tick)}
                </text>
            {/each}
            <text x={8} y={height - 8} class="fill-faint text-[10px]">x → · z ↑ · {unit}</text>
        </svg>
    {/if}

    <div class="absolute top-1 right-1.5 flex flex-col gap-1">
        <button
            type="button"
            class="btn btn-ghost btn-sm size-6 px-0"
            title="Add an object right of the others"
            aria-label="Add an object"
            onclick={addObject}>
            <Icon icon={plus} class="size-3.5" />
        </button>
        {#if selectedObject}
            <button
                type="button"
                class="btn btn-ghost btn-sm text-danger size-6 px-0"
                title="Delete ‘{selectedObject.name}’"
                aria-label="Delete ‘{selectedObject.name}’"
                onclick={() => removeObject(selectedObject.id)}>
                <Icon icon={trash} class="size-3.5" />
            </button>
        {/if}
    </div>

    {#if error}
        <button
            type="button"
            class="bg-panel border-line text-danger absolute bottom-1 left-1/2 -translate-x-1/2 rounded-md border px-2 py-0.5 text-xs shadow"
            title="Dismiss"
            onclick={() => (error = null)}>
            {error}
        </button>
    {/if}
</div>
