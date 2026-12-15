<script lang="ts">
    import type { NpyArray } from '$lib/api/npy';
    import { complexPart, scaled, type ComplexPart } from '$lib/results';
    import Plot, { type PlotBand, type PlotSeries } from './Plot.svelte';

    let {
        frequencies,
        values,
        unit,
        frequencyScale,
        frequencyUnit,
        band = null,
        title = 'Spectrum'
    }: {
        frequencies: NpyArray;
        values: NpyArray;
        /** The SI unit of the values. */
        unit: string;
        frequencyScale: number;
        frequencyUnit: string;
        /** The project's frequency range, in display units. */
        band?: { start: number; end: number } | null;
        title?: string;
    } = $props();

    let mode = $state<'db' | 'phase' | 'reim'>('db');

    const x = $derived(scaled(frequencies, frequencyScale));
    const series = $derived.by((): PlotSeries[] => {
        const part = (p: ComplexPart) => complexPart(values, p);
        switch (mode) {
            case 'db':
                return [{ label: '|·| (dB)', values: part('db') }];
            case 'phase':
                return [{ label: 'phase (°)', values: part('phase') }];
            case 'reim':
                return [
                    { label: `Re (${unit || '1'})`, values: part('re') },
                    { label: `Im (${unit || '1'})`, values: part('im'), dash: true }
                ];
        }
    });
    const yLabel = $derived(
        mode === 'db' ? `dB re 1 ${unit || ''}`.trim() : mode === 'phase' ? '°' : unit || '1'
    );
    const bands = $derived<PlotBand[]>(
        band ? [{ ...band, color: 'rgb(127 127 127 / 0.12)', label: 'frequency range' }] : []
    );
</script>

<div class="grid gap-1">
    <div class="flex items-center gap-3">
        <h4 class="text-muted text-xs font-medium tracking-wide uppercase">{title}</h4>
        <div class="ml-auto flex gap-1 text-xs" role="group" aria-label="Spectrum view">
            {#each [['db', 'dB'], ['phase', 'Phase'], ['reim', 'Re / Im']] as [id, label] (id)}
                <button
                    type="button"
                    class={[
                        'rounded px-2 py-0.5',
                        mode === id ? 'bg-accent-soft text-accent' : 'text-muted hover:bg-hover'
                    ]}
                    aria-pressed={mode === id}
                    onclick={() => (mode = id as typeof mode)}>
                    {label}
                </button>
            {/each}
        </div>
    </div>
    <Plot {x} {series} xLabel="f ({frequencyUnit})" {yLabel} {bands} />
</div>
