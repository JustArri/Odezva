<script lang="ts">
    import { ticks } from '$lib/geometry';
    import { formatNumber } from '$lib/units';

    let {
        xs,
        ys,
        xLabel,
        yLabel,
        yMin,
        yMax,
        band
    }: {
        xs: number[];
        ys: number[];
        xLabel: string;
        yLabel: string;
        /** Fixed y range; otherwise the data's. */
        yMin?: number;
        yMax?: number;
        /** An x range to shade, such as the project's frequency band. */
        band?: { start: number; end: number } | null;
    } = $props();

    let width = $state(400);
    const height = 160;
    const pad = { left: 44, right: 10, top: 16, bottom: 30 };

    const xRange = $derived({ min: xs[0] ?? 0, max: xs.at(-1) ?? 1 });
    const yRange = $derived.by(() => {
        let min = yMin ?? Math.min(...ys);
        let max = yMax ?? Math.max(...ys);
        if (!(max > min)) {
            min -= 1;
            max += 1;
        }
        return { min, max };
    });
    const x = (value: number) =>
        pad.left +
        ((value - xRange.min) / (xRange.max - xRange.min || 1)) * (width - pad.left - pad.right);
    const y = (value: number) => {
        const clamped = Math.min(yRange.max, Math.max(yRange.min, value));
        return (
            pad.top +
            (1 - (clamped - yRange.min) / (yRange.max - yRange.min)) *
                (height - pad.top - pad.bottom)
        );
    };

    const points = $derived(xs.map((value, index) => `${x(value)},${y(ys[index])}`).join(' '));
    const xTicks = $derived(ticks(xRange.min, xRange.max, Math.max(2, Math.floor(width / 90))));
    const yTicks = $derived(ticks(yRange.min, yRange.max, 4));
</script>

<div class="w-full" bind:clientWidth={width}>
    <svg {width} {height} class="block" role="img" aria-label="{yLabel} over {xLabel}">
        {#if band}
            <rect
                x={x(Math.max(band.start, xRange.min))}
                y={pad.top}
                width={Math.max(
                    0,
                    x(Math.min(band.end, xRange.max)) - x(Math.max(band.start, xRange.min))
                )}
                height={height - pad.top - pad.bottom}
                class="fill-accent-soft" />
        {/if}
        {#each yTicks as tick (tick)}
            <line
                x1={pad.left}
                x2={width - pad.right}
                y1={y(tick)}
                y2={y(tick)}
                class="stroke-line" />
            <text
                x={pad.left - 4}
                y={y(tick) + 3}
                text-anchor="end"
                class="fill-muted text-[10px] tabular-nums">
                {formatNumber(tick)}
            </text>
        {/each}
        {#each xTicks as tick (tick)}
            <text
                x={x(tick)}
                y={height - pad.bottom + 13}
                text-anchor="middle"
                class="fill-muted text-[10px] tabular-nums">
                {formatNumber(tick)}
            </text>
        {/each}
        <text x={width - pad.right} y={height - 3} text-anchor="end" class="fill-faint text-[10px]">
            {xLabel}
        </text>
        <text x={4} y={10} class="fill-faint text-[10px]">{yLabel}</text>
        <polyline {points} fill="none" class="stroke-accent" stroke-width="1.5" />
    </svg>
</div>
