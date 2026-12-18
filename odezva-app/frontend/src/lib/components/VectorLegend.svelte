<script lang="ts">
    import { vectorColor, vectorColormaps, type VectorColormapId } from '$lib/vectorColormaps';

    let {
        colors,
        dark,
        axes = ['x', 'y', 'z'],
        size = 52
    }: {
        colors: VectorColormapId;
        dark: boolean;
        /** What the field's x, y and z are called, for the labels. */
        axes?: [string, string, string];
        /** The disk's diameter, px. */
        size?: number;
    } = $props();

    let canvas = $state<HTMLCanvasElement>();

    // The x–y plane at z = 0 out to the top of the range, +x right and +y up.
    $effect(() => {
        if (!canvas) return;
        const ratio = Math.min(window.devicePixelRatio || 1, 2);
        const n = Math.round(size * ratio);
        canvas.width = n;
        canvas.height = n;
        const pixels = new Uint8ClampedArray(n * n * 4);
        for (let row = 0; row < n; row++) {
            for (let column = 0; column < n; column++) {
                const u = ((column + 0.5) / n) * 2 - 1;
                const v = 1 - ((row + 0.5) / n) * 2;
                if (u * u + v * v > 1) continue;
                const at = 4 * (row * n + column);
                pixels.set([...vectorColor(u, v, 0, 1, colors, dark), 255], at);
            }
        }
        canvas.getContext('2d')?.putImageData(new ImageData(pixels, n, n), 0, 0);
    });

    const swatch = (z: number) => `rgb(${vectorColor(0, 0, z, 1, colors, dark).join(' ')})`;
</script>

<div
    class="text-muted grid content-start justify-items-center gap-1 self-start text-[10px]"
    role="img"
    aria-label="Colors of the field's direction: {vectorColormaps[colors].about}"
    title={vectorColormaps[colors].about}>
    <span>+{axes[1]}</span>
    <div class="flex items-center gap-0.5">
        <canvas
            bind:this={canvas}
            class="rounded-full"
            style:width="{size}px"
            style:height="{size}px">
        </canvas>
        <span>+{axes[0]}</span>
    </div>
    <div class="flex items-center gap-1">
        <span
            class="border-line-strong inline-block size-2.5 rounded-sm border"
            style:background={swatch(1)}>
        </span>
        +{axes[2]}
        <span
            class="border-line-strong inline-block size-2.5 rounded-sm border"
            style:background={swatch(-1)}>
        </span>
        −{axes[2]}
    </div>
</div>
