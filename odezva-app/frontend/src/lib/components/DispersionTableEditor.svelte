<script lang="ts">
    import type { DispersionTable, Units } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { parseTable, type LossColumn } from '$lib/dispersionTable';
    import { formatNumber, frequencyScale, frequencyUnits } from '$lib/units';
    import Help from './Help.svelte';

    let {
        title,
        symbol,
        table,
        units,
        commit
    }: {
        title: string;
        /** ε or μ. */
        symbol: string;
        table: DispersionTable | null | undefined;
        units: Units;
        commit: (table: DispersionTable | null) => Promise<unknown>;
    } = $props();

    let lossColumn = $state<LossColumn>('imaginary');
    let error = $state<string | null>(null);

    const scale = $derived(frequencyScale[units.frequency]);
    const unit = $derived(frequencyUnits[units.frequency]);

    async function load(file: File) {
        error = null;
        try {
            const points = parseTable(await file.text(), scale, lossColumn);
            await commit({ ...table, points });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function set(change: Partial<DispersionTable>) {
        error = null;
        try {
            await commit({ points: [], ...table, ...change });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<section class="grid gap-3">
    <label class="flex items-center gap-1.5">
        <input
            type="checkbox"
            class="accent-(--c-accent)"
            checked={!!table}
            onchange={(event) =>
                event.currentTarget.checked
                    ? set({ points: [], max_order: 6, error_limit: 0.01 })
                    : commit(null)} />
        <span class="eyebrow">{title}</span>
        <Help {title}>
            <p>
                {symbol}r as measured, at frequencies: fitted by vector fitting to poles, real or in
                conjugate pairs, that lose energy at every frequency.
            </p>
            <ul>
                <li>
                    The lowest order whose weighted RMS error <code>|{symbol}fit − {symbol}|</code>
                    is within the limit is used, up to the maximum order.
                </li>
                <li>
                    The fit replaces {symbol}r; conductivity is added to it, so leave DC conduction
                    out of the data.
                </li>
            </ul>
            <p>
                A file holds per line the frequency in {unit}, {symbol}′, {symbol}″ or tan δ, and
                optionally a weight, separated by spaces, tabs, commas or semicolons, as CST writes
                them.
            </p>
        </Help>
    </label>
    {#if table}
        <div class="flex flex-wrap items-end gap-3">
            <label class="flex flex-col gap-1">
                <span class="label">Third column</span>
                <select class="control w-auto" bind:value={lossColumn}>
                    <option value="imaginary">{symbol}″</option>
                    <option value="tan_delta">tan δ</option>
                </select>
            </label>
            <label class="btn btn-secondary cursor-pointer">
                Load file…
                <input
                    type="file"
                    accept=".txt,.csv,.dat,text/plain"
                    class="hidden"
                    onchange={(event) => {
                        const file = event.currentTarget.files?.[0];
                        event.currentTarget.value = '';
                        if (file) load(file);
                    }} />
            </label>
        </div>
        <p>
            {#if table.points.length}
                {table.points.length} points from {formatNumber(table.points[0].frequency / scale)}
                to {formatNumber(table.points[table.points.length - 1].frequency / scale)}
                {unit}.
            {:else}
                No points yet: load a file.
            {/if}
        </p>
        <div class="grid grid-cols-2 gap-3">
            <label class="flex flex-col gap-1">
                <span class="label">Maximum order</span>
                <input
                    type="number"
                    class="control"
                    min="1"
                    max="30"
                    step="1"
                    value={table.max_order ?? 6}
                    onchange={(event) => set({ max_order: Number(event.currentTarget.value) })} />
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">Error limit</span>
                <input
                    type="number"
                    class="control"
                    min="0"
                    step="any"
                    value={table.error_limit ?? 0.01}
                    onchange={(event) => set({ error_limit: Number(event.currentTarget.value) })} />
            </label>
        </div>
    {/if}
    {#if error}
        <p class="text-danger">{error}</p>
    {/if}
</section>
