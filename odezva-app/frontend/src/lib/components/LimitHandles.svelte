<script lang="ts">
    import { formatValue } from '$lib/units';

    // Handles at a color bar's ends, as CST's: dragging one moves that end of the range, a
    // double-click, or the × beside a fixed one, gives it back to the values.
    let {
        range,
        fixed,
        bottom = true,
        unit,
        onlimit
    }: {
        /** The range shown, low to high. */
        range: [number, number];
        /** Which ends the user fixed. */
        fixed: { top: boolean; bottom: boolean };
        /** Whether the bottom end moves on its own; a signed range moves both ends as one. */
        bottom?: boolean;
        unit: string;
        /** A dragged end's new value, or null to reset it. */
        onlimit: (edge: 'top' | 'bottom', value: number | null) => void;
    } = $props();

    let bar = $state<HTMLDivElement>();
    let drag = $state<{ edge: 'top' | 'bottom'; y: number; value: number } | null>(null);
    let start = { y: 0, value: 0, height: 1 };

    const span = $derived(range[1] - range[0] || 1);
    const edges = $derived<('top' | 'bottom')[]>(bottom ? ['top', 'bottom'] : ['top']);

    function down(event: PointerEvent, edge: 'top' | 'bottom') {
        if (event.button !== 0 || !bar) return;
        event.preventDefault();
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        const value = edge === 'top' ? range[1] : range[0];
        start = { y: event.clientY, value, height: bar.clientHeight || 1 };
        drag = { edge, y: edge === 'top' ? 0 : 1, value };
    }

    function move(event: PointerEvent) {
        if (!drag) return;
        const dy = (event.clientY - start.y) / start.height;
        let value = start.value - dy * span;
        // An end stays clear of the other.
        const gap = 0.02 * span;
        value =
            drag.edge === 'top' ? Math.max(value, range[0] + gap) : Math.min(value, range[1] - gap);
        drag = { ...drag, y: 1 - (value - range[0]) / span, value };
    }

    function up() {
        if (drag && drag.value !== (drag.edge === 'top' ? range[1] : range[0]))
            onlimit(drag.edge, drag.value);
        drag = null;
    }
</script>

<div bind:this={bar} class="pointer-events-none absolute inset-0">
    {#each edges as edge (edge)}
        {@const set = fixed[edge]}
        <button
            type="button"
            class={[
                'pointer-events-auto absolute -right-2 -left-2 h-2.5 cursor-ns-resize rounded-sm border',
                edge === 'top' ? '-top-1.5' : '-bottom-1.5',
                set ? 'border-fg bg-fg/70' : 'border-fg/60 bg-canvas/50 hover:bg-fg/30'
            ]}
            title="{edge === 'top' ? 'Top' : 'Bottom'} of the color range{set
                ? ', fixed'
                : ', the values’ own'}: drag to move it{set ? ', double-click to reset' : ''}"
            aria-label="{edge === 'top' ? 'Top' : 'Bottom'} of the color range"
            onpointerdown={(event) => down(event, edge)}
            onpointermove={move}
            onpointerup={up}
            onpointercancel={() => (drag = null)}
            ondblclick={() => set && onlimit(edge, null)}>
        </button>
        {#if set}
            <button
                type="button"
                class="text-muted hover:text-fg pointer-events-auto absolute -right-5 text-[10px] leading-none {edge ===
                'top'
                    ? '-top-1.5'
                    : '-bottom-1.5'}"
                title="Reset the {edge} of the color range to the values’ own"
                aria-label="Reset the {edge} of the color range"
                onclick={() => onlimit(edge, null)}>
                ×
            </button>
        {/if}
    {/each}
    {#if drag}
        <!-- Where the end goes, with its value. -->
        <span
            class="bg-fg absolute -inset-x-2 h-0.5"
            style:top="{Math.min(Math.max(drag.y, -0.5), 1.5) * 100}%">
            <span
                class="bg-panel text-fg absolute left-full ml-1 -translate-y-1/2 rounded px-1 text-[11px] whitespace-nowrap tabular-nums">
                {formatValue(drag.value)}
                {unit}
            </span>
        </span>
    {/if}
</div>
