<script lang="ts">
    import { formatNumber } from '$lib/units';
    import type { Cut } from '$lib/farField';

    /**
     * Cuts through a pattern on polar axes: angle 0 at the top, growing clockwise, as CST
     * draws them; the radius from `bottom` at the center to `top` at the rim.
     */
    let {
        cuts,
        top,
        bottom,
        unit,
        angleLabel
    }: {
        cuts: { label: string; cut: Cut; color: string }[];
        top: number;
        bottom: number;
        unit: string;
        /** The angle's name: θ or φ. */
        angleLabel: string;
    } = $props();

    const size = 360;
    const center = size / 2;
    const rim = size / 2 - 28;
    const rings = 4;

    const radius = (value: number) => {
        if (!Number.isFinite(value)) return 0;
        const share = (value - bottom) / (top - bottom || 1);
        return rim * Math.min(Math.max(share, 0), 1);
    };
    const point = (angle: number, r: number): [number, number] => {
        const a = (angle * Math.PI) / 180;
        return [center + r * Math.sin(a), center - r * Math.cos(a)];
    };
    const path = (cut: Cut) =>
        cut.angles
            .map((angle, i) => {
                const [x, y] = point(angle, radius(cut.values[i]));
                return `${i ? 'L' : 'M'}${x.toFixed(2)},${y.toFixed(2)}`;
            })
            .join(' ');

    let hover = $state<{ angle: number; values: string[] } | null>(null);

    function move(event: PointerEvent) {
        const svg = event.currentTarget as SVGSVGElement;
        const bounds = svg.getBoundingClientRect();
        const x = ((event.clientX - bounds.left) / bounds.width) * size - center;
        const y = center - ((event.clientY - bounds.top) / bounds.height) * size;
        if (Math.hypot(x, y) > rim + 10) {
            hover = null;
            return;
        }
        const angle = (Math.atan2(x, y) * 180) / Math.PI;
        hover = {
            angle,
            values: cuts.map(({ label, cut }) => {
                let best = 0;
                const off = (a: number) => Math.abs(((((a - angle) % 360) + 540) % 360) - 180);
                cut.angles.forEach((a, i) => {
                    if (off(a) < off(cut.angles[best])) best = i;
                });
                const value = cut.values[best];
                return `${label}: ${Number.isFinite(value) ? formatNumber(value) : '−∞'} ${unit} at ${formatNumber(cut.angles[best])}°`;
            })
        };
    }
</script>

<div class="grid gap-1">
    <svg
        viewBox="0 0 {size} {size}"
        class="w-full max-w-md"
        role="img"
        aria-label="Polar plot over {angleLabel}"
        onpointermove={move}
        onpointerleave={() => (hover = null)}>
        {#each Array.from({ length: rings }, (_, k) => k + 1) as k (k)}
            <circle
                cx={center}
                cy={center}
                r={(rim * k) / rings}
                fill="none"
                class="stroke-(--c-border)"
                stroke-width="1" />
            <text
                x={center + 3}
                y={center - (rim * k) / rings + 11}
                class="fill-(--c-muted) text-[9px]">
                {formatNumber(bottom + ((top - bottom) * k) / rings)}
            </text>
        {/each}
        {#each Array.from({ length: 12 }, (_, k) => k * 30) as angle (angle)}
            {@const [x, y] = point(angle, rim)}
            {@const [lx, ly] = point(angle, rim + 14)}
            <line
                x1={center}
                y1={center}
                x2={x}
                y2={y}
                class="stroke-(--c-border)"
                stroke-width="0.5" />
            <text x={lx} y={ly + 3} text-anchor="middle" class="fill-(--c-muted) text-[10px]">
                {angle > 180 && angleLabel === 'θ' ? angle - 360 : angle}°
            </text>
        {/each}
        {#each cuts as { cut, color, label } (label)}
            <path d={path(cut)} fill="none" stroke={color} stroke-width="1.8" />
        {/each}
        {#if hover}
            {@const [x, y] = point(hover.angle, rim)}
            <line
                x1={center}
                y1={center}
                x2={x}
                y2={y}
                class="stroke-(--c-accent)"
                stroke-width="1"
                stroke-dasharray="3 3" />
        {/if}
    </svg>
    <div class="flex flex-wrap gap-x-4 text-xs">
        {#each cuts as { label, color } (label)}
            <span class="flex items-center gap-1.5">
                <span class="inline-block h-0.5 w-4" style:background={color}></span>
                {label}
            </span>
        {/each}
        <span class="text-muted">{unit}, {angleLabel} clockwise from the top</span>
    </div>
    <p class="text-muted min-h-4 text-xs">
        {hover ? hover.values.join(' · ') : 'Point at the plot to read it.'}
    </p>
</div>
