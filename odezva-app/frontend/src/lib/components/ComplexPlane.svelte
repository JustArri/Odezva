<script lang="ts">
    import type { ComplexSeries } from '$lib/complexViews';
    import { formatNumber, formatValue } from '$lib/units';

    let {
        curves,
        frequencies,
        frequencyUnit,
        mode,
        radius = null,
        unit = ''
    }: {
        curves: { label: string; values: ComplexSeries; color?: string; dash?: boolean }[];
        /** In display units, one per value. */
        frequencies: ArrayLike<number>;
        frequencyUnit: string;
        /** `smith`: reflection coefficients inside the unit circle, with the
         * circles of constant normalized resistance and reactance. */
        mode: 'polar' | 'smith';
        /** The polar chart's outer radius; `null` fits the curves. */
        radius?: number | null;
        unit?: string;
    } = $props();

    // Each chart clips by its own path.
    const clip = `plane-clip-${Math.random().toString(36).slice(2)}`;

    const SIZE = 400;
    const CENTER = SIZE / 2;
    const R = SIZE / 2 - 24;
    const palette = [
        'var(--c-accent)',
        'var(--c-warn)',
        'var(--c-ok)',
        'var(--c-danger)',
        '#9b7bd8',
        '#d77bb0'
    ];

    /** A tidy step of about a quarter of `span`. */
    function niceStep(span: number): number {
        if (!(span > 0)) return 1;
        const raw = span / 4;
        const power = 10 ** Math.floor(Math.log10(raw));
        const fraction = raw / power;
        return (fraction < 1.5 ? 1 : fraction < 3.5 ? 2 : fraction < 7.5 ? 5 : 10) * power;
    }

    const outer = $derived.by(() => {
        if (mode === 'smith') return 1;
        if (radius != null && radius > 0) return radius;
        let peak = 0;
        for (const { values } of curves) {
            values.re.forEach((re, i) => {
                const magnitude = Math.hypot(re, values.im[i]);
                if (Number.isFinite(magnitude)) peak = Math.max(peak, magnitude);
            });
        }
        const step = niceStep(peak || 1);
        return Math.ceil((peak || 1) / step) * step;
    });
    const step = $derived(niceStep(outer));
    const rings = $derived(
        Array.from({ length: Math.round(outer / step) }, (_, i) => (i + 1) * step)
    );

    const toX = (re: number) => CENTER + (re / outer) * R;
    const toY = (im: number) => CENTER - (im / outer) * R;

    const paths = $derived(
        curves.map(({ values }) => {
            let path = '';
            let pen = false;
            values.re.forEach((re, i) => {
                const im = values.im[i];
                if (!Number.isFinite(re) || !Number.isFinite(im)) {
                    pen = false;
                    return;
                }
                path += `${pen ? 'L' : 'M'}${toX(re).toFixed(2)},${toY(im).toFixed(2)}`;
                pen = true;
            });
            return path;
        })
    );

    // Smith grid: resistance circles center (r/(1+r), 0), radius 1/(1+r);
    // reactance arcs center (1, 1/x), radius 1/|x|, clipped to the chart.
    const resistances = [0.2, 0.5, 1, 2, 5];
    const reactances = [0.2, 0.5, 1, 2, 5];

    let hover = $state<{ curve: number; index: number } | null>(null);
    let svg: SVGSVGElement;

    function move(event: PointerEvent) {
        const box = svg.getBoundingClientRect();
        const x = ((event.clientX - box.left) / box.width) * SIZE;
        const y = ((event.clientY - box.top) / box.height) * SIZE;
        let best: { curve: number; index: number } | null = null;
        let distance = 15 ** 2;
        curves.forEach(({ values }, curve) => {
            values.re.forEach((re, index) => {
                const d = (toX(re) - x) ** 2 + (toY(values.im[index]) - y) ** 2;
                if (d < distance) {
                    distance = d;
                    best = { curve, index };
                }
            });
        });
        hover = best;
    }

    const reading = $derived.by(() => {
        if (!hover) return null;
        const { values, label } = curves[hover.curve];
        const re = values.re[hover.index];
        const im = values.im[hover.index];
        const complex = (a: number, b: number) =>
            `${formatValue(a)} ${b < 0 ? '−' : '+'} j${formatValue(Math.abs(b))}`;
        const lines = [
            `${label} at ${formatNumber(frequencies[hover.index])} ${frequencyUnit}`,
            `${complex(re, im)} ${unit}`.trim(),
            `|·| ${formatValue(Math.hypot(re, im))}, ∠ ${formatValue((Math.atan2(im, re) * 180) / Math.PI)}°`
        ];
        if (mode === 'smith') {
            // z = (1 + Γ) / (1 − Γ), normalized to the reference impedance.
            const d = (1 - re) ** 2 + im ** 2;
            const r = (1 - re * re - im * im) / d;
            const x = (2 * im) / d;
            if (Number.isFinite(r)) lines.push(`z = ${complex(r, x)} (normalized)`);
        }
        return { lines, x: toX(re), y: toY(im) };
    });
</script>

<div class="grid gap-2">
    <svg
        bind:this={svg}
        viewBox="0 0 {SIZE} {SIZE}"
        class="w-full max-w-md self-center"
        role="img"
        aria-label={mode === 'smith' ? 'Smith chart' : 'Polar chart'}
        onpointermove={move}
        onpointerleave={() => (hover = null)}>
        <defs>
            <clipPath id={clip}>
                <circle cx={CENTER} cy={CENTER} r={R} />
            </clipPath>
        </defs>
        <g fill="none" stroke="var(--c-line)" stroke-width="1">
            {#if mode === 'smith'}
                <circle cx={CENTER} cy={CENTER} r={R} stroke="var(--c-muted)" />
                <g clip-path="url(#{clip})">
                    {#each resistances as r (r)}
                        <circle cx={toX(r / (1 + r))} cy={CENTER} r={R / (1 + r)} />
                    {/each}
                    {#each reactances as x (x)}
                        {#each [x, -x] as signed (signed)}
                            <circle cx={toX(1)} cy={toY(1 / signed)} r={R / x} />
                        {/each}
                    {/each}
                </g>
                <line x1={CENTER - R} y1={CENTER} x2={CENTER + R} y2={CENTER} />
            {:else}
                {#each rings as ring (ring)}
                    <circle cx={CENTER} cy={CENTER} r={(ring / outer) * R} />
                {/each}
                <line x1={CENTER - R} y1={CENTER} x2={CENTER + R} y2={CENTER} />
                <line x1={CENTER} y1={CENTER - R} x2={CENTER} y2={CENTER + R} />
            {/if}
        </g>
        <g fill="var(--c-muted)" font-size="10" font-family="system-ui, sans-serif">
            {#if mode === 'smith'}
                {#each resistances as r (r)}
                    <text x={toX((r - 1) / (r + 1)) + 2} y={CENTER - 3}>{r}</text>
                {/each}
                {#each reactances as x (x)}
                    {@const angle = Math.atan2(2 * x, x * x - 1)}
                    <text
                        x={CENTER + Math.cos(angle) * (R + 10)}
                        y={CENTER - Math.sin(angle) * (R + 10) + 3}
                        text-anchor="middle">
                        j{x}
                    </text>
                    <text
                        x={CENTER + Math.cos(angle) * (R + 10)}
                        y={CENTER + Math.sin(angle) * (R + 10) + 3}
                        text-anchor="middle">
                        −j{x}
                    </text>
                {/each}
            {:else}
                {#each rings as ring (ring)}
                    <text x={CENTER + (ring / outer) * R + 2} y={CENTER - 3}>
                        {formatValue(ring)}
                    </text>
                {/each}
                <text x={SIZE - 10} y={CENTER + 12} text-anchor="end">Re</text>
                <text x={CENTER + 4} y={12}>Im</text>
            {/if}
        </g>
        <g clip-path={mode === 'smith' ? undefined : `url(#${clip})`}>
            {#each paths as path, index (index)}
                <path
                    d={path}
                    fill="none"
                    stroke={curves[index].color ?? palette[index % palette.length]}
                    stroke-width="1.5"
                    stroke-dasharray={curves[index].dash ? '4 4' : undefined} />
            {/each}
        </g>
        {#each curves as { values, color }, index (index)}
            <!-- The lowest frequency, where each curve starts. -->
            {#if values.re.length}
                <circle
                    cx={toX(values.re[0])}
                    cy={toY(values.im[0])}
                    r="3"
                    fill={color ?? palette[index % palette.length]} />
            {/if}
        {/each}
        {#if reading}
            <circle
                cx={reading.x}
                cy={reading.y}
                r="4"
                fill="none"
                stroke="var(--c-fg)"
                stroke-width="1.5" />
        {/if}
    </svg>
    <div class="text-muted flex min-h-12 flex-wrap items-start gap-x-6 gap-y-1 text-xs">
        <div class="flex flex-wrap gap-x-4 gap-y-1">
            {#each curves as { label, color }, index (index)}
                <span class="inline-flex items-center gap-1.5">
                    <span
                        class="inline-block h-0.5 w-4"
                        style:background={color ?? palette[index % palette.length]}>
                    </span>
                    {label}
                </span>
            {/each}
            <span>· a dot marks the lowest frequency</span>
        </div>
        {#if reading}
            <div class="text-fg tabular-nums">
                {#each reading.lines as line (line)}
                    <div>{line}</div>
                {/each}
            </div>
        {/if}
    </div>
</div>
