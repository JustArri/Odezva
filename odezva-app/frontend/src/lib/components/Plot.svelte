<script lang="ts" module>
    export interface PlotSeries {
        label: string;
        /** `NaN` leaves a gap. */
        values: ArrayLike<number>;
        /** A CSS color; by default the next of the palette. */
        color?: string;
        dash?: boolean;
        /** Markers only, no line: values given at a few x, `NaN` elsewhere. */
        markers?: boolean;
        /** A guide, such as a goal's target, not data: placed markers do not read it. */
        guide?: boolean;
    }

    export interface PlotBand {
        start: number;
        end: number;
        /** A CSS color, usually translucent. */
        color: string;
        label?: string;
    }

    /** An image stretched over an x range behind everything: a material map. */
    export interface PlotBackdrop {
        image: CanvasImageSource;
        start: number;
        end: number;
        opacity: number;
    }
</script>

<script lang="ts">
    import uPlot from 'uplot';
    import 'uplot/dist/uPlot.min.css';
    import { untrack } from 'svelte';
    import { formatValue } from '$lib/units';

    let {
        x,
        series,
        xLabel,
        yLabel,
        yRange,
        xRange,
        bands = [],
        backdrop = null,
        height = 240,
        logX = false,
        markers = $bindable([])
    }: {
        x: ArrayLike<number>;
        series: PlotSeries[];
        xLabel: string;
        yLabel: string;
        /** A fixed y range, such as the peak of a whole field series. */
        yRange?: [number, number] | null;
        /** A fixed x range; without one, the data's, which dragging zooms. */
        xRange?: [number, number] | null;
        /** X ranges shaded behind the curves: objects, the frequency band. */
        bands?: PlotBand[];
        backdrop?: PlotBackdrop | null;
        height?: number;
        /** A logarithmic x axis; every x must be above 0. */
        logX?: boolean;
        /** Placed markers' x, which shift+click adds; each reads every curve there. */
        markers?: number[];
    } = $props();

    /** Series `index`'s value at `at`, interpolated between samples; NaN outside. */
    function valueAt(index: number, at: number): number {
        const values = series[index].values;
        let next = 0;
        while (next < x.length && x[next] < at) next++;
        if (next < x.length && x[next] === at) return values[next];
        if (next === 0 || next === x.length) return NaN;
        const [x0, x1, v0, v1] = [x[next - 1], x[next], values[next - 1], values[next]];
        return v0 + ((v1 - v0) * (at - x0)) / (x1 - x0);
    }

    /** The sample nearest `at`. */
    function snapped(at: number): number {
        let best = 0;
        for (let i = 1; i < x.length; i++) {
            if (Math.abs(x[i] - at) < Math.abs(x[best] - at)) best = i;
        }
        return x[best];
    }

    /** The x of series `index`'s smallest or largest value in the shown x range. */
    function extreme(index: number, largest: boolean): number | null {
        const [lo, hi] = plot
            ? [plot.scales.x.min ?? -Infinity, plot.scales.x.max ?? Infinity]
            : [-Infinity, Infinity];
        let found: number | null = null;
        let best = largest ? -Infinity : Infinity;
        const values = series[index].values;
        for (let i = 0; i < x.length; i++) {
            const value = values[i];
            if (x[i] < lo || x[i] > hi || !Number.isFinite(value)) continue;
            if (largest ? value > best : value < best) {
                best = value;
                found = x[i];
            }
        }
        return found;
    }

    // The curve each marker's Min and Max search on.
    let tracked = $state<number[]>([]);
    const curves = $derived(
        series.map((s, index) => ({ s, index })).filter(({ s }) => !s.markers && !s.guide)
    );

    function setMarker(index: number, at: number) {
        markers = markers.map((m, i) => (i === index ? at : m));
    }

    function onClick(event: MouseEvent) {
        if (!event.shiftKey || !plot) return;
        const area = plot.over.getBoundingClientRect();
        const left = event.clientX - area.left;
        if (
            left < 0 ||
            left > area.width ||
            event.clientY < area.top ||
            event.clientY > area.bottom
        )
            return;
        markers = [...markers, snapped(plot.posToVal(left, 'x'))];
    }

    function drawMarkers(u: uPlot) {
        if (!markers.length) return;
        const { ctx } = u;
        const { top, height: plotHeight, left, width } = u.bbox;
        const theme = colors();
        ctx.save();
        ctx.beginPath();
        ctx.rect(left, top, width, plotHeight);
        ctx.clip();
        ctx.strokeStyle = theme.fg;
        ctx.fillStyle = theme.fg;
        ctx.lineWidth = 1;
        ctx.setLineDash([2, 3]);
        ctx.font = `${10 * devicePixelRatio}px system-ui, sans-serif`;
        markers.forEach((at, i) => {
            const position = u.valToPos(at, 'x', true);
            ctx.beginPath();
            ctx.moveTo(position, top);
            ctx.lineTo(position, top + plotHeight);
            ctx.stroke();
            ctx.fillText(`M${i + 1}`, position + 3 * devicePixelRatio, top + 11 * devicePixelRatio);
        });
        ctx.restore();
    }

    let container: HTMLDivElement;
    let plot: uPlot | null = null;

    // Charts are canvas, so they read the theme's colors and redraw when it
    // changes.
    let themeVersion = $state(0);
    $effect(() => {
        const observer = new MutationObserver(() => themeVersion++);
        observer.observe(document.documentElement, {
            attributes: true,
            // The theme toggles a class; the accent sets style properties.
            attributeFilter: ['class', 'style']
        });
        return () => observer.disconnect();
    });

    function colors() {
        // Resolved through an element, so `color-mix(…)` and `var(…)` arrive
        // as plain colors the canvas understands.
        const probe = document.createElement('span');
        probe.style.display = 'none';
        document.body.append(probe);
        const get = (name: string) => {
            probe.style.color = `var(${name})`;
            return getComputedStyle(probe).color;
        };
        const resolved = {
            fg: get('--c-muted'),
            grid: get('--c-line'),
            palette: [
                get('--c-accent'),
                get('--c-warn'),
                get('--c-ok'),
                get('--c-danger'),
                '#9b7bd8',
                '#d77bb0'
            ]
        };
        probe.remove();
        return resolved;
    }

    /** Values with every `NaN` as a gap, which uPlot draws as `null`. */
    function gapped(values: ArrayLike<number>): ArrayLike<number | null> {
        for (let i = 0; i < values.length; i++) {
            if (Number.isNaN(values[i])) {
                return Array.from(values, (value) => (Number.isNaN(value) ? null : value));
            }
        }
        return values;
    }

    const data = $derived([x, ...series.map((s) => gapped(s.values))] as uPlot.AlignedData);
    // The chart is rebuilt only when what it shows changes shape.
    const structure = $derived(
        JSON.stringify([
            series.map((s) => [s.label, s.color, s.dash, s.markers]),
            xLabel,
            yLabel,
            height,
            logX
        ])
    );

    function axis(label: string, theme: ReturnType<typeof colors>): uPlot.Axis {
        return {
            label,
            stroke: theme.fg,
            grid: { stroke: theme.grid, width: 1 },
            ticks: { stroke: theme.grid, width: 1 },
            font: '11px system-ui, sans-serif',
            labelFont: '11px system-ui, sans-serif',
            labelSize: 18,
            // A log axis leaves its minor ticks unlabeled as `null`.
            values: (_u, splits) => splits.map((value) => (value == null ? '' : formatValue(value)))
        };
    }

    $effect(() => {
        void structure;
        void themeVersion;
        return untrack(() => {
            const theme = colors();
            const options: uPlot.Options = {
                width: container.clientWidth || 600,
                height,
                cursor: { drag: { x: true, y: false } },
                scales: {
                    x: {
                        time: false,
                        distr: logX ? 3 : 1,
                        range: (_u, min, max) =>
                            xRange ? [xRange[0], xRange[1]] : xPadded(min, max)
                    },
                    y: { range: (_u, min, max) => fixedOrPadded(min, max) }
                },
                axes: [axis(xLabel, theme), { ...axis(yLabel, theme), size: 56 }],
                series: [
                    {
                        label: xLabel,
                        value: (_u, value) => (value == null ? '—' : formatValue(value))
                    },
                    ...series.map((s, index) => ({
                        label: s.label,
                        stroke: s.color ?? theme.palette[index % theme.palette.length],
                        width: 1.5,
                        dash: s.dash ? [4, 4] : undefined,
                        paths: s.markers ? () => null : undefined,
                        points: s.markers ? { show: true, size: 8 } : { show: false },
                        value: (_u: uPlot, value: number | null) =>
                            value == null ? '—' : formatValue(value)
                    }))
                ],
                hooks: { drawClear: [drawBands], draw: [drawMarkers] }
            };
            plot = new uPlot(options, data, container);
            return () => {
                plot?.destroy();
                plot = null;
            };
        });
    });

    /** The data's x range, widened where markers are drawn, so the first and
     * last sit inside the plot, whole and under the cursor. */
    function xPadded(min: number, max: number): uPlot.Range.MinMax {
        if (logX || !series.some((s) => s.markers)) return [min, max];
        const pad = max > min ? (max - min) * 0.04 : 1;
        return [min - pad, max + pad];
    }

    function fixedOrPadded(min: number, max: number): uPlot.Range.MinMax {
        if (yRange) return [yRange[0], yRange[1]];
        if (!(max > min)) return [min - 1, max + 1];
        const pad = (max - min) * 0.05;
        return [min - pad, max + pad];
    }

    function drawBands(u: uPlot) {
        if (!bands.length && !backdrop) return;
        const { ctx } = u;
        const { top, height: plotHeight, left, width } = u.bbox;
        ctx.save();
        ctx.beginPath();
        ctx.rect(left, top, width, plotHeight);
        ctx.clip();
        if (backdrop) {
            const start = u.valToPos(backdrop.start, 'x', true);
            const end = u.valToPos(backdrop.end, 'x', true);
            ctx.globalAlpha = backdrop.opacity;
            ctx.drawImage(backdrop.image, start, top, end - start, plotHeight);
            ctx.globalAlpha = 1;
        }
        for (const band of bands) {
            const start = u.valToPos(band.start, 'x', true);
            const end = u.valToPos(band.end, 'x', true);
            ctx.fillStyle = band.color;
            ctx.fillRect(start, top, end - start, plotHeight);
        }
        ctx.restore();
    }

    // New data, same chart: much cheaper than rebuilding, so a time slider
    // can step through a field series smoothly.
    $effect(() => {
        const next = data;
        void yRange;
        void xRange;
        void bands;
        void backdrop;
        untrack(() => plot?.setData(next, true));
    });

    // Shift+click places a marker; the table below reads the curves there.
    // Captured, since uPlot stops clicks at its overlay.
    $effect(() => {
        container.addEventListener('click', onClick, { capture: true });
        return () => container.removeEventListener('click', onClick, { capture: true });
    });

    $effect(() => {
        void markers.length;
        void markers.map((m) => m);
        untrack(() => plot?.redraw(false));
    });

    $effect(() => {
        const observer = new ResizeObserver(() => {
            plot?.setSize({ width: container.clientWidth, height });
        });
        observer.observe(container);
        return () => observer.disconnect();
    });
</script>

<div
    class="plot w-full"
    bind:this={container}
    role="img"
    aria-label="{yLabel} over {xLabel}"
    title="Shift+click places a marker">
</div>
{#if markers.length}
    <div class="overflow-x-auto">
        <table class="text-xs tabular-nums">
            <thead class="text-muted">
                <tr>
                    <th class="px-1 text-left font-normal">Marker</th>
                    <th class="px-1 text-left font-normal">{xLabel}</th>
                    {#each curves as { s, index } (index)}
                        <th class="px-1 text-right font-normal">{s.label}</th>
                    {/each}
                    <th class="px-1 text-left font-normal">Search</th>
                    <th></th>
                </tr>
            </thead>
            <tbody>
                {#each markers as at, m (m)}
                    {@const track = tracked[m] ?? curves[0]?.index ?? 0}
                    <tr>
                        <td class="px-1">M{m + 1}</td>
                        <td class="px-1">
                            <input
                                class="control w-24 py-0.5 text-xs"
                                aria-label="Marker {m + 1} position"
                                value={formatValue(at)}
                                onchange={(event) => {
                                    const next = Number(event.currentTarget.value);
                                    if (Number.isFinite(next)) setMarker(m, next);
                                }} />
                        </td>
                        {#each curves as { index } (index)}
                            <td class="px-1 text-right">{formatValue(valueAt(index, at))}</td>
                        {/each}
                        <td class="px-1 whitespace-nowrap">
                            <select
                                class="control w-auto py-0.5 text-xs"
                                aria-label="Curve marker {m + 1} searches on"
                                value={track}
                                onchange={(event) => {
                                    const next = tracked.slice();
                                    next[m] = Number(event.currentTarget.value);
                                    tracked = next;
                                }}>
                                {#each curves as { s, index } (index)}
                                    <option value={index}>{s.label}</option>
                                {/each}
                            </select>
                            {#each [false, true] as largest (largest)}
                                <button
                                    type="button"
                                    class="btn btn-sm"
                                    title="Move M{m + 1} to the curve's {largest
                                        ? 'largest'
                                        : 'smallest'} value in the shown range"
                                    onclick={() => {
                                        const found = extreme(track, largest);
                                        if (found != null) setMarker(m, found);
                                    }}>
                                    {largest ? 'Max' : 'Min'}
                                </button>
                            {/each}
                        </td>
                        <td>
                            <button
                                type="button"
                                class="btn btn-sm"
                                aria-label="Remove marker {m + 1}"
                                onclick={() => {
                                    markers = markers.filter((_, i) => i !== m);
                                    tracked = tracked.filter((_, i) => i !== m);
                                }}>
                                ✕
                            </button>
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
    </div>
{/if}

<style>
    .plot :global(.u-legend) {
        font-size: 11px;
        color: var(--c-muted);
        text-align: left;
    }
    .plot :global(.u-legend .u-marker) {
        width: 0.8em;
        height: 0.8em;
    }
    .plot :global(.u-select) {
        background: var(--c-accent-soft);
    }
</style>
