<script lang="ts">
    /**
     * A mask's cells as squares colored by state, `j` upward and `k` in
     * slices side by side. Cells tied by symmetry to an earlier one are
     * pale; with `onpick`, the free ones are buttons.
     */
    let {
        size,
        states,
        levels,
        freeCell,
        cell = 18,
        onpick
    }: {
        size: number[];
        states: number[];
        levels: number;
        /** For every cell, the free cell it follows. */
        freeCell?: number[];
        cell?: number;
        onpick?: (free: number, linear: number) => void;
    } = $props();

    const [ni, nj, nk] = $derived([size[0] ?? 1, size[1] ?? 1, size[2] ?? 1]);
    const tied = $derived.by(() => {
        const seen = new Set<number>();
        return (freeCell ?? []).map((free) => {
            if (seen.has(free)) return true;
            seen.add(free);
            return false;
        });
    });
    const fill = (state: number) =>
        state === 0
            ? 'var(--color-inset)'
            : `color-mix(in srgb, var(--color-accent) ${Math.round((100 * state) / Math.max(1, levels - 1))}%, var(--color-inset))`;
    const range = (n: number) => Array.from({ length: n }, (_, index) => index);
</script>

<div class="flex flex-wrap gap-3">
    {#each range(nk) as k (k)}
        <div
            class="grid gap-px"
            style:grid-template-columns="repeat({ni}, {cell}px)"
            title={nk > 1 ? `k = ${k}` : undefined}>
            {#each range(nj).reverse() as j (j)}
                {#each range(ni) as i (i)}
                    {@const linear = i + ni * (j + nj * k)}
                    {@const state = states[linear] ?? 0}
                    {#if onpick && freeCell && !tied[linear]}
                        <button
                            type="button"
                            class="border-line-strong hover:border-accent rounded-[2px] border"
                            style:width="{cell}px"
                            style:height="{cell}px"
                            style:background={fill(state)}
                            aria-label="Cell {i}, {j}{nk > 1 ? `, ${k}` : ''}: state {state}"
                            title="({i}, {j}{nk > 1 ? `, ${k}` : ''}) state {state}"
                            onclick={() => onpick(freeCell[linear], linear)}>
                        </button>
                    {:else}
                        <span
                            class={[
                                'border-line rounded-[2px] border',
                                tied[linear] && 'opacity-45'
                            ]}
                            style:width="{cell}px"
                            style:height="{cell}px"
                            style:background={fill(state)}>
                        </span>
                    {/if}
                {/each}
            {/each}
        </div>
    {/each}
</div>
