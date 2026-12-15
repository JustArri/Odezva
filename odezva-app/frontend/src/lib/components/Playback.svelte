<script lang="ts">
    import Icon from '@iconify/svelte';
    import playIcon from '@iconify-icons/lucide/play';
    import pauseIcon from '@iconify-icons/lucide/pause';
    import { ui } from '$lib/state/ui.svelte';

    let {
        times,
        unit,
        axis = 't',
        index = $bindable(0)
    }: {
        /** The sample times (or other axis values), in display units. */
        times: ArrayLike<number>;
        unit: string;
        axis?: string;
        index?: number;
    } = $props();

    const speeds = [1, 2, 5, 10, 15, 30, 60, 120];

    const count = $derived(times.length);
    const current = $derived(Math.min(Math.max(index, 0), Math.max(count - 1, 0)));

    let playing = $state(false);

    // Advances by wall-clock time, so speeds above the display's refresh
    // rate skip frames instead of slowing down.
    $effect(() => {
        if (!playing || count < 2) return;
        const fps = ui.playbackFps;
        let start = performance.now();
        let from = current;
        let request = requestAnimationFrame(function step(now) {
            const advanced = Math.floor(((now - start) * fps) / 1000);
            if (advanced > 0) {
                index = (from + advanced) % count;
                from = index;
                start += (advanced * 1000) / fps;
            }
            request = requestAnimationFrame(step);
        });
        return () => cancelAnimationFrame(request);
    });

    /**
     * Decimals that tell samples apart: those of the mean step, so the label
     * keeps one width while it plays.
     */
    const decimals = $derived.by(() => {
        if (count < 2) return 0;
        const step = Math.abs(times[count - 1] - times[0]) / (count - 1);
        return step > 0 ? Math.min(Math.max(-Math.floor(Math.log10(step)), 0), 12) : 0;
    });
    const label = (value: number) => value.toFixed(decimals);

    // Wide enough for the longest label, in digit widths.
    const width = $derived.by(() => {
        let longest = 0;
        for (const value of [times[0], times[count - 1]]) {
            if (value != null) longest = Math.max(longest, label(value).length);
        }
        return `${axis.length + longest + unit.length + 2 * String(count).length + 7}ch`;
    });
</script>

<div class="flex items-center gap-3 text-xs">
    <button
        type="button"
        class="btn btn-secondary size-7 shrink-0 px-0"
        aria-label={playing ? 'Pause' : 'Play'}
        disabled={count < 2}
        onclick={() => (playing = !playing)}>
        <Icon icon={playing ? pauseIcon : playIcon} class="size-3.5" />
    </button>
    <select
        class="control h-7 w-auto shrink-0 py-0 text-xs"
        aria-label="Playback speed"
        title="Frames per second"
        value={ui.playbackFps}
        onchange={(event) => (ui.playbackFps = Number(event.currentTarget.value))}>
        {#each speeds as speed (speed)}
            <option value={speed}>{speed} fps</option>
        {/each}
    </select>
    <input
        type="range"
        class="range min-w-0 flex-1"
        style:--fill="{count > 1 ? (current / (count - 1)) * 100 : 0}%"
        min="0"
        max={Math.max(count - 1, 0)}
        value={current}
        aria-label={axis}
        oninput={(event) => {
            playing = false;
            index = Number(event.currentTarget.value);
        }} />
    <span
        class="shrink-0 text-right whitespace-nowrap tabular-nums"
        style:width
        title={count ? `${axis} = ${times[current]} ${unit}` : undefined}>
        {axis} = {count ? label(times[current]) : '—'}
        {unit}
        <span class="text-faint">({current + 1}/{count})</span>
    </span>
</div>
