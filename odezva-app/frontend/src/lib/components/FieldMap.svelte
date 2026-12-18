<script lang="ts">
    import ViewPanel from './ViewPanel.svelte';
    import type { Snippet } from 'svelte';
    import { fitToPane } from '$lib/fitPane';
    import { colormapGradient } from '$lib/colormaps';
    import {
        fitAspect,
        mapRange,
        nearest,
        rasterize,
        ticks,
        type VectorColors
    } from '$lib/fieldMap';
    import { ui } from '$lib/state/ui.svelte';
    import { formatValue } from '$lib/units';
    import { isolineLevels, isolines as isolineSegments } from '$lib/isolines';
    import MathName from './MathName.svelte';
    import VectorLegend from './VectorLegend.svelte';

    let {
        overlay,
        panel,
        x,
        z,
        values,
        regions = null,
        blank = null,
        materialsAt = null,
        diverging,
        lengthUnit,
        valueName,
        valueUnit,
        structure = [],
        structureOpacity = 0.25,
        range: fixed = null,
        maxHeight = 720,
        axes = ['x', 'z'],
        vectors = null,
        isolines = null
    }: {
        /** How many isolines to draw, inside the color scale; none when null. */
        isolines?: number | null;
        /** Ascending node coordinates, in display units. */
        x: ArrayLike<number>;
        z: ArrayLike<number>;
        /** `[nx, nz]` values, x outer; null while they load, which draws the axes and structure alone. */
        values: ArrayLike<number> | null;
        /** Each node's material id, as `values`: the map blends only within a material. */
        regions?: ArrayLike<number> | null;
        /** Materials that hold no field, left clear. */
        blank?: ReadonlySet<number> | null;
        /** The geometry's material id at each pixel of a `width` × `height` map,
         * rows from the top, so objects keep their shape on a coarse grid. */
        materialsAt?: ((width: number, height: number) => ArrayLike<number>) | null;
        /** Signed values, colored about zero with the diverging color map chosen. */
        diverging: boolean;
        lengthUnit: string;
        /** What the values are, such as `Re y`. */
        valueName: string;
        valueUnit: string;
        /** Objects drawn over the field: SVG paths in display units with y = −z, as the canvas draws them. */
        structure?: { name: string; path: string; matrix: string; fill: string }[];
        /** How opaque the objects' fill is, 0–1; their outlines always show. */
        structureOpacity?: number;
        /** The color scale's range; from the values when absent, so frames of a series can share one. */
        range?: [number, number] | null;
        /** The tallest the map gets; it also shrinks to fit the pane with what follows it. */
        maxHeight?: number;
        /** The axes `x` and `z` stand for: a 3D field's cutting plane has others. */
        axes?: [string, string];
        /** Colors from the whole vector, its components as `values`, which are its length. */
        vectors?: VectorColors | null;
        /** Controls over the map's bottom edge, such as a player. */
        overlay?: Snippet;
        /** Controls over the map's right side, which a button shows or hides. */
        panel?: Snippet;
    } = $props();

    const xLabel = $derived(`${axes[0]} (${lengthUnit})`);
    const zLabel = $derived(`${axes[1]} (${lengthUnit})`);
    const margin = { left: 56, right: 12, top: 8, bottom: 40 };
    const barWidth = 64;
    const minHeight = 160;

    let containerWidth = $state(0);
    let root = $state<HTMLDivElement>();
    let fitHeight = $state(Infinity);

    // The map's height that keeps it, its readout and the elements after it,
    // such as a player, within the pane that scrolls it.
    $effect(() => {
        const element = root;
        if (!element) return;
        return fitToPane(
            element,
            () => canvasHeight(),
            (height) => (fitHeight = height)
        );
    });

    // The canvas's laid-out height, so the rest of the map's own height is known.
    const canvasHeight = () => canvas?.getBoundingClientRect().height ?? 0;
    let canvas = $state<HTMLCanvasElement>();

    let dark = $state(false);
    $effect(() => {
        const root = document.documentElement;
        dark = root.classList.contains('dark');
        const observer = new MutationObserver(() => (dark = root.classList.contains('dark')));
        observer.observe(root, { attributes: true, attributeFilter: ['class'] });
        return () => observer.disconnect();
    });

    const xMin = $derived(x[0]);
    const xMax = $derived(x[x.length - 1]);
    const zMin = $derived(z[0]);
    const zMax = $derived(z[z.length - 1]);
    const box = $derived(
        fitAspect(
            xMax - xMin,
            zMax - zMin,
            Math.max(120, containerWidth - margin.left - margin.right - barWidth),
            Math.max(minHeight, Math.min(maxHeight, fitHeight))
        )
    );
    const colormap = $derived(ui.fieldColormap(diverging ? 'diverging' : 'sequential'));
    const range = $derived<[number, number]>(
        fixed ?? (values ? mapRange(values, diverging) : [0, 1])
    );

    // Kept while the size and geometry hold, so a series' frames do not redo it.
    const pixelMaterials = $derived.by(() => {
        if (typeof window === 'undefined') return null;
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const [width, height] = [Math.round(box.width * ratio), Math.round(box.height * ratio)];
        return regions && materialsAt && width > 0 && height > 0
            ? materialsAt(width, height)
            : null;
    });

    $effect(() => {
        if (!canvas) return;
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const width = Math.round(box.width * ratio);
        const height = Math.round(box.height * ratio);
        canvas.width = width;
        canvas.height = height;
        if (!values) return;
        const pixels = rasterize(
            values,
            x,
            z,
            width,
            height,
            range,
            colormap,
            dark,
            ui.fieldSmooth,
            regions,
            blank,
            pixelMaterials,
            vectors
        );
        canvas.getContext('2d')?.putImageData(new ImageData(pixels, width, height), 0, 0);
    });

    // Isolines in world units, y = −z, as the structure is drawn.
    const isolinePath = $derived.by(() => {
        if (!isolines || !values || vectors) return '';
        const skip = regions && blank?.size ? (node: number) => blank.has(regions[node]) : null;
        const flat = isolineSegments(values, x, z, isolineLevels(range, isolines), skip);
        const parts: string[] = [];
        for (let s = 0; s < flat.length; s += 4) {
            parts.push(`M${flat[s]} ${-flat[s + 1]}L${flat[s + 2]} ${-flat[s + 3]}`);
        }
        return parts.join('');
    });

    const xTicks = $derived(ticks(xMin, xMax, Math.max(2, Math.round(box.width / 90))));
    const zTicks = $derived(ticks(zMin, zMax, Math.max(2, Math.round(box.height / 60))));
    const barTicks = $derived(values && !vectors ? ticks(range[0], range[1], 4) : []);
    const px = (value: number) => ((value - xMin) / (xMax - xMin || 1)) * box.width;
    const pz = (value: number) => box.height - ((value - zMin) / (zMax - zMin || 1)) * box.height;
    const pBar = (value: number) =>
        box.height - ((value - range[0]) / (range[1] - range[0] || 1)) * box.height;

    // World to pixels: x right, z up, at the map's equal scale.
    const scale = $derived(box.width / (xMax - xMin || 1));
    const world = $derived(
        `translate(${-xMin * scale} ${box.height + zMin * scale}) scale(${scale})`
    );

    let hover = $state<{ i: number; k: number } | null>(null);

    function onMove(event: PointerEvent) {
        const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
        const fx = (event.clientX - rect.left) / rect.width;
        const fz = 1 - (event.clientY - rect.top) / rect.height;
        hover = {
            i: nearest(x, xMin + fx * (xMax - xMin)),
            k: nearest(z, zMin + fz * (zMax - zMin))
        };
    }
</script>

<div
    class="relative grid gap-1 [contain:inline-size]"
    bind:this={root}
    bind:clientWidth={containerWidth}>
    {#if panel}
        <ViewPanel>{@render panel()}</ViewPanel>
    {/if}
    <div
        class="group/view relative"
        style:height="{box.height + margin.top + margin.bottom}px"
        style:width="{margin.left + box.width + margin.right + barWidth}px">
        <canvas
            bind:this={canvas}
            class="absolute cursor-crosshair"
            style:left="{margin.left}px"
            style:top="{margin.top}px"
            style:width="{box.width}px"
            style:height="{box.height}px"
            style:image-rendering={ui.fieldSmooth ? 'auto' : 'pixelated'}
            aria-label="{valueName} over x and z"
            onpointermove={onMove}
            onpointerleave={() => (hover = null)}>
        </canvas>
        {#if overlay}
            <div
                class="absolute"
                style:left="{margin.left}px"
                style:top="{margin.top + box.height}px"
                style:width="{box.width}px">
                <div class="absolute inset-x-0 bottom-0">{@render overlay()}</div>
            </div>
        {/if}
        <svg
            class="pointer-events-none absolute inset-0 overflow-visible text-[11px]"
            width={margin.left + box.width + margin.right + barWidth}
            height={box.height + margin.top + margin.bottom}>
            <g transform="translate({margin.left} {margin.top})" class="fill-muted stroke-muted">
                {#if isolinePath}
                    <svg width={box.width} height={box.height} overflow="hidden">
                        <path
                            transform={world}
                            d={isolinePath}
                            fill="none"
                            stroke="#000"
                            stroke-opacity="0.6"
                            stroke-width="1"
                            vector-effect="non-scaling-stroke" />
                    </svg>
                {/if}
                {#if structure.length}
                    <svg width={box.width} height={box.height} overflow="hidden">
                        <g transform={world}>
                            {#each structure as object, index (index)}
                                <g transform={object.matrix}>
                                    <path
                                        d={object.path}
                                        fill={object.fill}
                                        fill-opacity={structureOpacity}
                                        fill-rule="evenodd"
                                        class="stroke-fg"
                                        stroke-opacity="0.7"
                                        stroke-width="1"
                                        vector-effect="non-scaling-stroke" />
                                </g>
                            {/each}
                        </g>
                    </svg>
                {/if}
                <rect
                    width={box.width}
                    height={box.height}
                    fill="none"
                    class="stroke-line-strong" />
                {#each xTicks as t (t)}
                    <line x1={px(t)} x2={px(t)} y1={box.height} y2={box.height + 4} />
                    <text x={px(t)} y={box.height + 16} text-anchor="middle" stroke="none">
                        {formatValue(t)}
                    </text>
                {/each}
                {#each zTicks as t (t)}
                    <line x1={-4} x2={0} y1={pz(t)} y2={pz(t)} />
                    <text x={-7} y={pz(t)} dy="0.32em" text-anchor="end" stroke="none">
                        {formatValue(t)}
                    </text>
                {/each}
                <text x={box.width / 2} y={box.height + 34} text-anchor="middle" stroke="none">
                    {xLabel}
                </text>
                <text
                    transform="translate({-margin.left + 10} {box.height / 2}) rotate(-90)"
                    text-anchor="middle"
                    stroke="none">
                    {zLabel}
                </text>
                {#if hover}
                    <circle
                        cx={px(x[hover.i])}
                        cy={pz(z[hover.k])}
                        r="4"
                        fill="none"
                        class="stroke-fg"
                        stroke-width="1.5" />
                {/if}
                <g transform="translate({box.width + 16} 0)">
                    {#each barTicks as t (t)}
                        <line x1={12} x2={16} y1={pBar(t)} y2={pBar(t)} />
                        <text x={19} y={pBar(t)} dy="0.32em" stroke="none">{formatValue(t)}</text>
                    {/each}
                    {#if values && !vectors}
                        <text x={0} y={box.height + 16} stroke="none" class="fill-muted">
                            {valueUnit}
                        </text>
                    {/if}
                </g>
            </g>
        </svg>
        {#if vectors}
            <div
                class="absolute"
                style:left="{margin.left + box.width + 2}px"
                style:top="{margin.top}px">
                <VectorLegend colors={vectors.colors} {dark} size={44} />
            </div>
        {:else}
            <div
                class="border-line-strong absolute border"
                style:left="{margin.left + box.width + 16}px"
                style:top="{margin.top}px"
                style:width="12px"
                style:height="{box.height}px"
                style:background={values ? colormapGradient(colormap, dark) : 'none'}>
            </div>
        {/if}
    </div>
    <p class="text-muted h-4 text-xs tabular-nums" aria-live="polite">
        {#if !values}
            Loading the field…
        {:else if hover}
            {axes[0]} = {formatValue(x[hover.i])}
            {lengthUnit}, {axes[1]} = {formatValue(z[hover.k])}
            {lengthUnit}: <MathName name={valueName} /> = {#if vectors}{@const node =
                    hover.i * z.length + hover.k}({(['x', 'y', 'z'] as const)
                    .map((c) => formatValue(vectors[c]?.[node] ?? 0))
                    .join(', ')}), length {formatValue(values[node])}{:else}{formatValue(
                    values[hover.i * z.length + hover.k]
                )}{/if}
            {valueUnit}
        {:else if vectors}
            <!-- The bar shows a scalar's range; the vector legend has no numbers. -->
            <MathName name={valueName} /> full color at {formatValue(range[1])}
            {valueUnit}
        {/if}
    </p>
</div>
