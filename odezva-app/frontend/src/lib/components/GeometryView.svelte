<script lang="ts">
    import { page } from '$app/state';
    import type { Boundary } from '$lib/generated/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { domainExtent, objectSpans, ticks } from '$lib/geometry';
    import { cssColor } from '$lib/materials';
    import { formatNumber, lengthUnits } from '$lib/units';
    import { select, selectedId } from '$lib/selection';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const unit = $derived(lengthUnits[details.units.length]);
    const extent = $derived(domainExtent(details));
    const spans = $derived(objectSpans(details));
    const selected = $derived(page.params.section === 'objects' ? selectedId() : null);
    const background = $derived(details.materials.find((m) => m.id === details.domain.background));

    let width = $state(800);
    const height = 112;
    const margin = { left: 28, right: 28 };
    const band = { top: 18, bottom: 70 };

    // A little room beyond the domain for the boundary marks.
    const view = $derived.by(() => {
        if (!extent) return null;
        const span = extent.end - extent.start || 1;
        return { start: extent.start, end: extent.end, span };
    });
    const x = (z: number) =>
        view
            ? margin.left + ((z - view.start) / view.span) * (width - margin.left - margin.right)
            : 0;

    const axis = $derived(
        view ? ticks(view.start, view.end, Math.max(2, Math.floor(width / 110))) : []
    );

    const objects = $derived(
        spans.map((span) => {
            const object = details.objects.find((entry) => entry.id === span.id)!;
            const material = details.materials.find((entry) => entry.id === object.material);
            return { ...span, name: object.name, material };
        })
    );

    const marks: Record<Boundary, { label: string; style: string }> = {
        open: { label: 'open', style: 'stroke-muted [stroke-dasharray:3_3]' },
        electric: { label: 'PEC', style: 'stroke-fg [stroke-width:3]' },
        magnetic: { label: 'PMC', style: 'stroke-accent [stroke-width:3]' },
        periodic: { label: 'periodic', style: 'stroke-ok [stroke-dasharray:6_2]' }
    };

    const faces = $derived(
        extent
            ? [
                  { z: extent.start, boundary: details.domain.boundaries.z_min, anchor: 'start' },
                  { z: extent.end, boundary: details.domain.boundaries.z_max, anchor: 'end' }
              ]
            : []
    );
</script>

<div
    class="border-line bg-inset relative h-28 shrink-0 border-b select-none"
    bind:clientWidth={width}>
    {#if !view || !extent}
        <div class="text-faint flex h-full items-center justify-center text-xs">
            Add an object to give the domain a size.
        </div>
    {:else}
        <svg {width} {height} class="block" role="img" aria-label="Geometry along z">
            <defs>
                <pattern
                    id="padding-hatch"
                    width="6"
                    height="6"
                    patternUnits="userSpaceOnUse"
                    patternTransform="rotate(45)">
                    <line x1="0" y1="0" x2="0" y2="6" class="stroke-line-strong" stroke-width="1" />
                </pattern>
            </defs>

            <!-- The background fills the domain; padding is hatched. -->
            <rect
                role="button"
                tabindex="-1"
                aria-label="Domain"
                class="cursor-pointer"
                x={x(extent.start)}
                y={band.top}
                width={x(extent.end) - x(extent.start)}
                height={band.bottom - band.top}
                fill={cssColor(background?.color, 0.25)}
                onclick={() => select(store.id, 'domain', null)}
                onkeydown={() => {}} />
            {#each [[extent.start, extent.box.start], [extent.box.end, extent.end]] as [from, to], index (index)}
                {#if to > from}
                    <rect
                        x={x(from)}
                        y={band.top}
                        width={x(to) - x(from)}
                        height={band.bottom - band.top}
                        fill="url(#padding-hatch)"
                        pointer-events="none" />
                {/if}
            {/each}

            {#each objects as object (object.id)}
                {@const left = x(object.start)}
                {@const w = Math.max(1, x(object.end) - left)}
                <g
                    role="button"
                    tabindex="-1"
                    aria-label="Object {object.name}"
                    class="cursor-pointer"
                    onclick={() => select(store.id, 'objects', object.id)}
                    onkeydown={() => {}}>
                    <title>
                        {object.name} · {object.material?.name ?? '?'} · {formatNumber(
                            object.start
                        )} … {formatNumber(object.end)}
                        {unit}
                    </title>
                    <rect
                        x={left}
                        y={band.top + 4}
                        width={w}
                        height={band.bottom - band.top - 8}
                        rx="2"
                        fill={cssColor(object.material?.color, 0.8)}
                        class={object.id === selected ? 'stroke-accent' : 'stroke-line-strong'}
                        stroke-width={object.id === selected ? 2.5 : 1} />
                    {#if w > object.name.length * 6.5 + 8}
                        <text
                            x={left + w / 2}
                            y={(band.top + band.bottom) / 2 + 4}
                            text-anchor="middle"
                            class="fill-fg pointer-events-none text-[11px]">
                            {object.name}
                        </text>
                    {/if}
                </g>
            {/each}

            {#each faces as face (face.anchor)}
                {@const mark = marks[face.boundary]}
                <line
                    x1={x(face.z)}
                    x2={x(face.z)}
                    y1={band.top - 6}
                    y2={band.bottom + 6}
                    class={mark.style}
                    stroke-width="1.5" />
                <text
                    x={x(face.z) + (face.anchor === 'start' ? 3 : -3)}
                    y={band.top - 6}
                    text-anchor={face.anchor}
                    class="fill-muted text-[10px]">
                    {mark.label}
                </text>
            {/each}

            <line
                x1={margin.left}
                x2={width - margin.right}
                y1={band.bottom + 10}
                y2={band.bottom + 10}
                class="stroke-line-strong" />
            {#each axis as tick, index (tick)}
                <line
                    x1={x(tick)}
                    x2={x(tick)}
                    y1={band.bottom + 10}
                    y2={band.bottom + 14}
                    class="stroke-line-strong" />
                <text
                    x={x(tick)}
                    y={band.bottom + 26}
                    text-anchor="middle"
                    class="fill-muted text-[10px] tabular-nums">
                    {formatNumber(tick)}{index === axis.length - 1 ? ` ${unit}` : ''}
                </text>
            {/each}
        </svg>
    {/if}
</div>
