<script lang="ts">
    import { untrack } from 'svelte';
    import { errorMessage } from '$lib/api/fetch';
    import type { JobId, OutputId, Resonances } from '$lib/generated/runtime/models';
    import { loadResonances } from '$lib/results';
    import { formatNumber, formatValue } from '$lib/units';

    let {
        job,
        output,
        dataset,
        columns = [],
        band,
        frequencyScale,
        frequencyUnit,
        timeScale,
        timeUnit,
        unit
    }: {
        job: JobId;
        output: OutputId;
        /** The time signal's dataset. */
        dataset: string;
        /** Labels of the dataset's columns, when it has several. */
        columns?: string[];
        /** The frequencies of interest, in the display unit. */
        band: { start: number; end: number } | null;
        frequencyScale: number;
        frequencyUnit: string;
        timeScale: number;
        timeUnit: string;
        /** The signal's unit. */
        unit: string;
    } = $props();

    let start = $state('');
    let end = $state('');
    let column = $state(0);
    let found = $state<Resonances | null>(null);
    let error = $state<string | null>(null);
    let busy = $state(false);

    // A new signal starts over from the frequencies of interest.
    $effect(() => {
        void dataset;
        untrack(() => {
            start = band ? formatNumber(band.start) : '';
            end = band ? formatNumber(band.end) : '';
        });
        column = 0;
        found = null;
        error = null;
        request++;
        busy = false;
    });

    function hertz(text: string): number | undefined {
        const value = Number(text.trim());
        return text.trim() && Number.isFinite(value) ? value * frequencyScale : undefined;
    }

    let request = 0;

    async function find() {
        const mine = ++request;
        busy = true;
        error = null;
        try {
            const answer = await loadResonances(job, output, {
                dataset,
                column,
                bandStart: hertz(start),
                bandEnd: hertz(end)
            });
            if (mine === request) found = answer;
        } catch (caught) {
            if (mine !== request) return;
            found = null;
            error = errorMessage(caught);
        } finally {
            if (mine === request) busy = false;
        }
    }
</script>

<div class="grid gap-2">
    <h4 class="eyebrow">Resonances</h4>
    <div class="text-muted flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
        {#if columns.length > 1}
            <select class="control py-0.5 text-xs" aria-label="Signal to fit" bind:value={column}>
                {#each columns as label, index (index)}
                    <option value={index}>{label}</option>
                {/each}
            </select>
        {/if}
        <span class="inline-flex items-center gap-1.5">
            from
            <input
                class="control w-20 py-0.5 text-xs"
                inputmode="decimal"
                aria-label="Band start"
                bind:value={start} />
            to
            <input
                class="control w-20 py-0.5 text-xs"
                inputmode="decimal"
                aria-label="Band end"
                bind:value={end} />
            {frequencyUnit}
        </span>
        <button type="button" class="btn btn-secondary btn-sm" disabled={busy} onclick={find}>
            {busy ? 'Fitting…' : 'Find'}
        </button>
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {:else if found}
        {#if found.resonances.length === 0}
            <p class="text-muted text-xs">No decaying mode within the band.</p>
        {:else}
            <table class="w-full border-collapse text-left text-xs tabular-nums">
                <thead class="text-muted">
                    <tr class="border-line border-b">
                        <th class="py-1 pr-4 font-normal">f ({frequencyUnit})</th>
                        <th class="py-1 pr-4 font-normal">Q</th>
                        <th class="py-1 pr-4 font-normal">α (1/s)</th>
                        <th class="py-1 pr-4 font-normal">Amplitude ({unit || '1'})</th>
                        <th class="py-1 font-normal">Phase (°)</th>
                    </tr>
                </thead>
                <tbody>
                    {#each found.resonances as mode (mode.frequency)}
                        <tr class="border-line border-b last:border-0">
                            <td class="py-1 pr-4">
                                {formatNumber(mode.frequency / frequencyScale)}
                            </td>
                            <td class="py-1 pr-4">{formatValue(mode.q)}</td>
                            <td class="py-1 pr-4">{mode.decay_rate.toExponential(4)}</td>
                            <td class="py-1 pr-4">
                                {mode.amplitude != null ? mode.amplitude.toExponential(3) : '—'}
                            </td>
                            <td class="py-1">
                                {mode.phase != null
                                    ? formatValue((mode.phase * 180) / Math.PI)
                                    : '—'}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
        <p class="text-muted text-xs">
            Fitted from
            {found.window ? formatValue(found.window.start / timeScale) : '?'} to
            {found.window ? formatValue(found.window.end / timeScale) : '?'}
            {timeUnit}, after the drives end; amplitudes and phases at the window’s start.
            {#if found.residual != null}
                Residual {found.residual.toExponential(1)}: the share of the signal in the band the
                modes do not explain.
            {/if}
        </p>
    {/if}
</div>
