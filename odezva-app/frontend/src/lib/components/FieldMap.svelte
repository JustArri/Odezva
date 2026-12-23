<script lang="ts">
    import * as THREE from 'three';
    import LimitHandles from './LimitHandles.svelte';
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
    import LineChart from './LineChart.svelte';
    import Icon from '@iconify/svelte';
    import rulerIcon from '@iconify-icons/lucide/ruler-dimension-line';
    import closeIcon from '@iconify-icons/lucide/x';
    import { sampleAlong } from '$lib/fieldLine';
    import VectorLegend from './VectorLegend.svelte';
    import { glyph, glyphPaths } from '$lib/schematic';
    import { symbolColor, type SymbolKind } from '$lib/loadSymbols';

    let {
        overlay,
        panel,
        mode,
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
        draft = false,
        range: fixed = null,
        limits = null,
        maxHeight = 720,
        axes = ['x', 'z'],
        vectors = null,
        isolines = null,
        devices = []
    }: {
        /**
         * Ports, sources and elements in display units: those along the map
         * as glyphs from `from` to `to`, those across it (`to` null) as a
         * mark where they cross.
         */
        devices?: { from: [number, number]; to: [number, number] | null; kind: SymbolKind }[];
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
        /** `edges`, when given, are stroked in place of `path`'s outline. */
        structure?: {
            name: string;
            path: string;
            edges?: string | null;
            matrix: string;
            fill: string;
        }[];
        /** How opaque the objects' fill is, 0–1; their outlines always show. */
        structureOpacity?: number;
        /** Drawn at a lower resolution and scaled up, as while a field plays. */
        draft?: boolean;
        /** The color scale's range; from the values when absent, so frames of a series can share one. */
        range?: [number, number] | null;
        /** Handles on the color bar that move its ends, with which ends are fixed. */
        limits?: {
            fixed: { top: boolean; bottom: boolean };
            bottom: boolean;
            onlimit: (
                edge: 'top' | 'bottom',
                value: number | null,
                shown: [number, number]
            ) => void;
        } | null;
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
        /** What the map is, such as a cut or a 3D view, a switch at its top middle. */
        mode?: Snippet;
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

    // The canvas's pixels: the screen's, or in a draft at most DRAFT_PIXELS, which the
    // browser scales up; a full-screen map interpolated takes too long for each frame.
    const DRAFT_PIXELS = 300_000;
    const raster = $derived.by(() => {
        if (typeof window === 'undefined') return { width: 0, height: 0 };
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const [width, height] = [box.width * ratio, box.height * ratio];
        const shrink = draft ? Math.min(1, Math.sqrt(DRAFT_PIXELS / (width * height || 1))) : 1;
        return { width: Math.round(width * shrink), height: Math.round(height * shrink) };
    });

    // Kept while the size and geometry hold, so a series' frames do not redo it.
    const pixelMaterials = $derived.by(() => {
        const { width, height } = raster;
        return regions && materialsAt && width > 0 && height > 0
            ? materialsAt(width, height)
            : null;
    });

    $effect(() => {
        if (!canvas) return;
        const { width, height } = raster;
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

    /** Pixels a device's glyph is long at least, as the 3D views keep it. */
    const GLYPH_PIXELS = 30;
    const color = (kind: SymbolKind) => `#${new THREE.Color(symbolColor(kind)).getHexString()}`;
    // Each device's glyph as a matrix from its own frame, along x from −½ to ½,
    // and the leads beside it, in world units with y = −z.
    const drawnDevices = $derived(
        devices.map(({ from, to, kind }) => {
            const [a, b] = [from, to ?? from].map(([u, v]) => [u, -v]);
            const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
            const total = Math.hypot(dx, dy);
            const length = Math.max(total * 0.5, GLYPH_PIXELS / (scale || 1));
            const [ux, uy] = total > 0 ? [dx / total, dy / total] : [1, 0];
            const middle = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
            const lead = (sign: number) => [
                middle[0] + sign * ux * length * 0.5,
                middle[1] + sign * uy * length * 0.5
            ];
            const leads =
                to && total > length
                    ? `M${a[0]},${a[1]} L${lead(-1).join(',')} M${lead(1).join(',')} L${b[0]},${b[1]}`
                    : '';
            const matrix = `matrix(${ux * length} ${uy * length} ${-uy * length} ${ux * length} ${middle[0]} ${middle[1]})`;
            return {
                across: !to,
                at: a,
                leads,
                matrix,
                color: color(kind),
                ...glyphPaths(glyph(kind), 1)
            };
        })
    );

    let hover = $state<{ i: number; k: number } | null>(null);

    // The field along a line: with the ruler on, a drag on the map draws the line, and a
    // plot shows the values along it.
    let drawing = $state(false);
    let line = $state<{ from: [number, number]; to: [number, number] } | null>(null);
    let dragging = false;

    /** The pointer's place on the map, in its units. */
    function placeOf(event: PointerEvent): [number, number] {
        const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
        const fx = Math.min(Math.max((event.clientX - rect.left) / rect.width, 0), 1);
        const fz = Math.min(Math.max(1 - (event.clientY - rect.top) / rect.height, 0), 1);
        return [xMin + fx * (xMax - xMin), zMin + fz * (zMax - zMin)];
    }

    function onDown(event: PointerEvent) {
        if (!drawing) return;
        const at = placeOf(event);
        line = { from: at, to: at };
        dragging = true;
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    }

    function onUp() {
        dragging = false;
        // A click without a drag leaves no line.
        if (line && line.from[0] === line.to[0] && line.from[1] === line.to[1]) line = null;
    }

    const profile = $derived.by(() => {
        if (!line || !values) return null;
        const skip = regions && blank?.size ? (node: number) => blank.has(regions[node]) : null;
        return sampleAlong(values, x, z, line.from, line.to, 240, skip);
    });

    function onMove(event: PointerEvent) {
        if (dragging && line) line = { from: line.from, to: placeOf(event) };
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
        <ViewPanel {mode}>{@render panel()}</ViewPanel>
    {/if}
    {#if values && !vectors}
        <button
            type="button"
            class={[
                'btn btn-ghost btn-sm bg-panel/80 absolute top-1.5 size-7 px-0',
                panel ? 'right-10' : 'right-1.5',
                drawing && 'text-accent'
            ]}
            title={drawing
                ? 'Stop drawing lines; the plot stays until closed'
                : 'The field along a line: drag across the map to draw one'}
            aria-label="Field along a line"
            aria-pressed={drawing}
            onclick={() => (drawing = !drawing)}>
            <Icon icon={rulerIcon} class="size-3.5" />
        </button>
    {/if}
    {#if profile && line}
        <!-- From the filled end to the open one. -->
        <div
            class="bg-panel/90 border-line absolute top-3 left-16 z-10 w-96 max-w-[calc(100%-5rem)] rounded-md border px-2 py-1.5 backdrop-blur-sm">
            <div class="text-muted flex items-center gap-2 text-xs">
                <span class="tabular-nums">
                    <MathName name={valueName} /> from ({formatValue(line.from[0])}, {formatValue(
                        line.from[1]
                    )}) to ({formatValue(line.to[0])}, {formatValue(line.to[1])})
                    {lengthUnit}
                </span>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm ml-auto size-6 px-0"
                    title="Remove the line"
                    aria-label="Remove the line"
                    onclick={() => (line = null)}>
                    <Icon icon={closeIcon} class="size-3.5" />
                </button>
            </div>
            <LineChart
                xs={profile.distance}
                ys={profile.value}
                xLabel="distance ({lengthUnit})"
                yLabel={valueUnit} />
        </div>
    {/if}
    <div
        class="group/view relative"
        style:height="{box.height + margin.top + margin.bottom}px"
        style:width="{margin.left + box.width + margin.right + barWidth}px">
        <canvas
            bind:this={canvas}
            class={['absolute cursor-crosshair', drawing && 'touch-none']}
            style:left="{margin.left}px"
            style:top="{margin.top}px"
            style:width="{box.width}px"
            style:height="{box.height}px"
            style:image-rendering={ui.fieldSmooth ? 'auto' : 'pixelated'}
            aria-label="{valueName} over x and z"
            onpointermove={onMove}
            onpointerdown={onDown}
            onpointerup={onUp}
            onpointerleave={() => (hover = null)}>
        </canvas>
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
                                        fill-rule="nonzero"
                                        class="stroke-fg"
                                        stroke-opacity="0.7"
                                        stroke-width={object.edges ? 0 : 1}
                                        vector-effect="non-scaling-stroke" />
                                    {#if object.edges}
                                        <path
                                            d={object.edges}
                                            fill="none"
                                            class="stroke-fg"
                                            stroke-opacity="0.7"
                                            stroke-width="1"
                                            vector-effect="non-scaling-stroke" />
                                    {/if}
                                </g>
                            {/each}
                        </g>
                    </svg>
                {/if}
                {#if drawnDevices.length}
                    <svg width={box.width} height={box.height} overflow="hidden">
                        <g transform={world}>
                            {#each drawnDevices as device, index (index)}
                                {#if device.across}
                                    <circle
                                        cx={device.at[0]}
                                        cy={device.at[1]}
                                        r={5 / (scale || 1)}
                                        fill="none"
                                        stroke={device.color}
                                        stroke-width="2"
                                        vector-effect="non-scaling-stroke" />
                                    <circle
                                        cx={device.at[0]}
                                        cy={device.at[1]}
                                        r={1.5 / (scale || 1)}
                                        fill={device.color} />
                                {:else}
                                    <path
                                        d={device.leads}
                                        fill="none"
                                        class="stroke-fg"
                                        stroke-width="1"
                                        vector-effect="non-scaling-stroke" />
                                    <g transform={device.matrix}>
                                        <path
                                            d={device.stroke}
                                            fill="none"
                                            stroke={device.color}
                                            stroke-width="1.5"
                                            stroke-linejoin="round"
                                            vector-effect="non-scaling-stroke" />
                                        <path d={device.fill} fill={device.color} />
                                    </g>
                                {/if}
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
                {#if line}
                    <line
                        x1={px(line.from[0])}
                        y1={pz(line.from[1])}
                        x2={px(line.to[0])}
                        y2={pz(line.to[1])}
                        class="stroke-fg"
                        stroke-width="1.5" />
                    <circle cx={px(line.from[0])} cy={pz(line.from[1])} r="3" class="fill-fg" />
                    <circle
                        cx={px(line.to[0])}
                        cy={pz(line.to[1])}
                        r="3"
                        fill="none"
                        class="stroke-fg"
                        stroke-width="1.5" />
                {/if}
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
                {#if values && limits}
                    <LimitHandles
                        {range}
                        fixed={limits.fixed}
                        bottom={limits.bottom}
                        unit={valueUnit}
                        onlimit={(edge, value) => limits.onlimit(edge, value, range)} />
                {/if}
            </div>
        {/if}
    </div>
    <!-- Below the map rather than over it: a map may be too narrow to hold it. -->
    {#if overlay}
        <div class="max-w-xl">{@render overlay()}</div>
    {/if}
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
