<script lang="ts" module>
    // The players on screen, the one Space plays last: the newest, or the
    // one last used.
    const players: symbol[] = [];
</script>

<script lang="ts">
    import Icon from '@iconify/svelte';
    import playIcon from '@iconify-icons/lucide/play';
    import pauseIcon from '@iconify-icons/lucide/pause';
    import { ui } from '$lib/state/ui.svelte';
    import { formatValue } from '$lib/units';
    import { playbackPosition } from '$lib/playback';
    import { untrack, type Snippet } from 'svelte';

    let {
        times,
        unit,
        axis = 't',
        smoothing = false,
        index = $bindable(0),
        playing = $bindable(false),
        overlay = false,
        onmove,
        children
    }: {
        /** The sample times (or other axis values), in display units. */
        times: ArrayLike<number>;
        unit: string;
        axis?: string;
        /** Whether it offers to play between frames, `index` then fractional. */
        smoothing?: boolean;
        index?: number;
        /** Whether it plays. */
        playing?: boolean;
        /** Laid out over a view, as video players are: the slider across, the rest below. */
        overlay?: boolean;
        /** Called when the user plays it or moves it. */
        onmove?: () => void;
        /** More controls at its end, such as the frames of a period. */
        children?: Snippet;
    } = $props();

    const smooth = $derived(smoothing && ui.playbackSmooth);

    const me = Symbol('player');
    function use() {
        const at = players.indexOf(me);
        if (at >= 0) players.splice(at, 1);
        players.push(me);
    }
    $effect(() => {
        use();
        return () => {
            const at = players.indexOf(me);
            if (at >= 0) players.splice(at, 1);
        };
    });
    function toggle() {
        playing = !playing;
        use();
        if (playing) onmove?.();
    }
    // Space plays and pauses, unless the focus is where it types or presses.
    function onkeydown(event: KeyboardEvent) {
        if (event.key !== ' ' || event.repeat || event.ctrlKey || event.metaKey || event.altKey)
            return;
        if (players.at(-1) !== me || count < 2) return;
        const target = event.target as HTMLElement | null;
        if (target?.closest('input, textarea, select, button, [contenteditable]')) return;
        event.preventDefault();
        toggle();
    }

    const speeds = [1, 2, 5, 10, 15, 30, 60, 120];

    const count = $derived(times.length);
    const current = $derived(Math.min(Math.max(index, 0), Math.max(count - 1, 0)));
    // The frame the label counts and the time between frames it shows.
    const whole = $derived(Math.round(current));
    const time = $derived.by(() => {
        const low = Math.floor(current);
        const fraction = current - low;
        if (!count) return 0;
        if (fraction <= 0 || low + 1 >= count) return times[low];
        return times[low] + fraction * (times[low + 1] - times[low]);
    });

    // Advances by the display's frame times from where it started, so speeds
    // above its refresh rate skip frames instead of slowing down. It reads
    // the frame it starts from untracked: tracking it restarted the clock
    // on every frame, at a time that could be after the next frame's, and
    // the frames then stepped back.
    $effect(() => {
        if (!playing || count < 2) return;
        const fps = ui.playbackFps;
        const continuous = smooth;
        const frames = count;
        const from = untrack(() => current);
        let start: number | null = null;
        let request = requestAnimationFrame(function step(now) {
            start ??= now;
            index = playbackPosition(from, ((now - start) * fps) / 1000, frames, continuous);
            request = requestAnimationFrame(step);
        });
        return () => cancelAnimationFrame(request);
    });

    // The mean spacing of the samples.
    const spacing = $derived(count < 2 ? 0 : Math.abs(times[count - 1] - times[0]) / (count - 1));

    /**
     * Decimals that tell samples apart: those of the spacing, so the label
     * keeps one width while it plays.
     */
    const decimals = $derived(
        spacing > 0 ? Math.min(Math.max(-Math.floor(Math.log10(spacing)), 0), 12) : 0
    );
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

<svelte:window {onkeydown} />

<div class={['flex items-center text-xs', overlay ? 'flex-wrap gap-x-2 gap-y-1' : 'gap-3']}>
    <button
        type="button"
        class="btn btn-secondary size-7 shrink-0 px-0"
        aria-label={playing ? 'Pause' : 'Play'}
        disabled={count < 2}
        onclick={toggle}>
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
    {#if smoothing}
        <label
            class="flex shrink-0 items-center gap-1"
            title="Blends the frames around each moment, for smooth motion between snapshots">
            <input
                type="checkbox"
                checked={ui.playbackSmooth}
                onchange={(event) => {
                    ui.playbackSmooth = event.currentTarget.checked;
                    if (!ui.playbackSmooth) index = Math.round(current);
                }} />
            Smooth
        </label>
    {/if}
    <input
        type="range"
        class={['range min-w-0 flex-1', overlay && 'order-first basis-full']}
        style:--fill="{count > 1 ? (current / (count - 1)) * 100 : 0}%"
        min="0"
        max={Math.max(count - 1, 0)}
        step={smooth ? 'any' : 1}
        value={current}
        aria-label={axis}
        oninput={(event) => {
            playing = false;
            use();
            index = Number(event.currentTarget.value);
            onmove?.();
        }} />
    <span
        class="shrink-0 text-right whitespace-nowrap tabular-nums"
        style:width
        title={count ? `${axis} = ${time} ${unit}` : undefined}>
        {axis} = {count ? label(time) : '—'}
        {unit}
        <span class="text-faint">({whole + 1}/{count})</span>
    </span>
    {#if spacing > 0 && !overlay}
        <span
            class="text-faint shrink-0 whitespace-nowrap tabular-nums"
            title="Between consecutive samples">
            Δ{axis} = {formatValue(spacing)}
            {unit}
        </span>
    {/if}
    {@render children?.()}
</div>
