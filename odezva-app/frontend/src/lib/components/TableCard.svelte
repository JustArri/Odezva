<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import plus from '@iconify-icons/lucide/plus';
    import x from '@iconify-icons/lucide/x';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { TableInfo, TablePatch } from '$lib/generated/editor/models';
    import { formatNumber } from '$lib/units';
    import { lookup, parseTableText, tableText, type LookupKind } from '$lib/tables';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    let { store, table }: { store: ProjectStore; table: TableInfo } = $props();

    /** Rows shown before *Show all*. */
    const SHOWN = 50;

    let failure = $state<string | null>(null);
    let showAll = $state(false);
    let text = $state<string | null>(null);
    let kind = $state<LookupKind>('spline');
    let keyColumn = $state(0);
    let valueColumn = $state(1);

    const sources = $derived(table.rows.map((row) => row.map((cell) => cell.expression)));
    const shown = $derived(showAll ? table.rows : table.rows.slice(0, SHOWN));

    async function update(patch: TablePatch) {
        failure = null;
        try {
            await edits.tables.update(store, table.id, patch);
        } catch (error) {
            failure = errorMessage(error);
            throw error;
        }
    }

    const setCell = (r: number, c: number, expression: string) =>
        update({
            rows: sources.map((row, i) =>
                i === r ? row.map((cell, j) => (j === c ? expression : cell)) : row
            )
        });

    const renameColumn = (c: number, name: string) =>
        update({ columns: table.columns.map((column, j) => (j === c ? name.trim() : column)) });

    /** A row after the last: a key column steps on as far again, the rest repeat. */
    function addRow() {
        const last = table.rows[table.rows.length - 1];
        const before = table.rows[table.rows.length - 2];
        const row = last.map((cell, c) => {
            const a = before?.[c].value;
            const b = cell.value;
            if (table.keys[c] && a?.kind === 'value' && b?.kind === 'value')
                return formatNumber(2 * b.value - a.value);
            return cell.expression;
        });
        update({ rows: [...sources, row] }).catch(() => {});
    }

    const removeRow = (r: number) =>
        update({ rows: sources.filter((_, i) => i !== r) }).catch(() => {});

    async function applyText() {
        if (text === null) return;
        const parsed = parseTableText(text);
        try {
            await update({ columns: parsed.columns ?? table.columns, rows: parsed.rows });
            text = null;
        } catch {
            // Shown above; the text stays to fix.
        }
    }

    async function remove() {
        try {
            await edits.tables.remove(store, table.id);
        } catch (error) {
            await ask('Could not delete', errorMessage(error), []);
        }
    }

    // The plot: the rows as dots and the lookup between them.
    const WIDTH = 320;
    const HEIGHT = 150;
    const PAD = 8;
    const numbers = (c: number) =>
        table.rows.map((row) => (row[c]?.value.kind === 'value' ? row[c].value.value : NaN));
    const plot = $derived.by(() => {
        if (!table.keys[keyColumn] || valueColumn >= table.columns.length) return null;
        const keys = numbers(keyColumn);
        const values = numbers(valueColumn);
        if (values.some((value) => !Number.isFinite(value))) return null;
        const low = Math.min(keys[0], keys[keys.length - 1]);
        const high = Math.max(keys[0], keys[keys.length - 1]);
        const curve: [number, number][] = [];
        for (let i = 0; i <= 200; i++) {
            const k = low + ((high - low) * i) / 200;
            const v = lookup(kind, k, keys, values);
            if (v !== null) curve.push([k, v]);
        }
        const all = [...values, ...curve.map(([, v]) => v)];
        const bottom = Math.min(...all);
        const top = Math.max(...all);
        const sx = (k: number) => PAD + ((k - low) / (high - low || 1)) * (WIDTH - 2 * PAD);
        const sy = (v: number) =>
            HEIGHT - PAD - ((v - bottom) / (top - bottom || 1)) * (HEIGHT - 2 * PAD);
        return {
            path: curve.map(([k, v], i) => `${i ? 'L' : 'M'}${sx(k)},${sy(v)}`).join(''),
            dots: keys.map((k, i) => [sx(k), sy(values[i])]),
            range: `${formatNumber(bottom)} to ${formatNumber(top)}`
        };
    });
</script>

<section class="border-line flex flex-col gap-3 rounded-md border p-3">
    <div class="flex items-center gap-2">
        <div class="w-44">
            <TextCell
                label="Name of table {table.name}"
                mono
                value={table.name}
                commit={(value) => update({ name: value.trim() })} />
        </div>
        <div class="min-w-0 flex-1">
            <TextCell
                label="Description of {table.name}"
                placeholder="description"
                value={table.description}
                commit={(value) => update({ description: value })} />
        </div>
        <button
            type="button"
            class="text-faint hover:bg-danger-soft hover:text-danger rounded p-1.5"
            aria-label="Delete {table.name}"
            title="Delete"
            onclick={remove}>
            <Icon icon={trash} class="size-4" />
        </button>
    </div>
    {#if failure}
        <p class="text-danger text-xs">{failure}</p>
    {/if}

    <div class="flex flex-wrap items-start gap-4">
        <div class="min-w-0 flex-1">
            {#if text === null}
                <div class="max-h-80 overflow-auto">
                    <table class="w-full text-xs">
                        <thead>
                            <tr>
                                <th class="text-faint w-8 text-right font-normal">#</th>
                                {#each table.columns as column, c (c)}
                                    <th class="font-normal">
                                        <div class="flex items-center gap-1">
                                            <TextCell
                                                label="Name of column {column}"
                                                mono
                                                value={column}
                                                commit={(value) => renameColumn(c, value)} />
                                            {#if table.keys[c]}
                                                <span
                                                    class="text-faint"
                                                    title="Rises or falls throughout: a key column">
                                                    key
                                                </span>
                                            {/if}
                                        </div>
                                    </th>
                                {/each}
                                <th class="w-6"></th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each shown as row, r (r)}
                                <tr>
                                    <td class="text-faint text-right">{r + 1}</td>
                                    {#each row as cell, c (c)}
                                        <td>
                                            <ExprInput
                                                info={cell}
                                                name="{table.name}.{table.columns[c]} row {r + 1}"
                                                commit={(expression) =>
                                                    setCell(r, c, expression)} />
                                        </td>
                                    {/each}
                                    <td>
                                        <button
                                            type="button"
                                            class="text-faint hover:text-danger rounded p-1"
                                            aria-label="Remove row {r + 1}"
                                            title="Remove the row"
                                            disabled={table.rows.length <= 2}
                                            onclick={() => removeRow(r)}>
                                            <Icon icon={x} class="size-3.5" />
                                        </button>
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>
                <div class="mt-2 flex flex-wrap items-center gap-1.5">
                    <button type="button" class="btn btn-sm" onclick={addRow}>
                        <Icon icon={plus} class="size-3.5" /> Row
                    </button>
                    <button
                        type="button"
                        class="btn btn-sm"
                        onclick={() => (text = tableText(table.columns, sources))}>
                        Edit as text
                    </button>
                    {#if table.rows.length > SHOWN}
                        <button
                            type="button"
                            class="btn btn-sm"
                            onclick={() => (showAll = !showAll)}>
                            {showAll ? `First ${SHOWN} rows` : `All ${table.rows.length} rows`}
                        </button>
                    {/if}
                </div>
            {:else}
                <textarea
                    class="control h-48 w-full font-mono text-xs"
                    aria-label="Table {table.name} as text"
                    spellcheck="false"
                    bind:value={text}>
                </textarea>
                <p class="text-muted text-xs">
                    One row a line, cells split by tabs, commas or spaces; a first line of names
                    sets the columns. Paste from a spreadsheet or a sweep's export.
                </p>
                <div class="mt-1 flex gap-1.5">
                    <button type="button" class="btn btn-primary btn-sm" onclick={applyText}>
                        Apply
                    </button>
                    <button type="button" class="btn btn-sm" onclick={() => (text = null)}>
                        Cancel
                    </button>
                </div>
            {/if}
        </div>

        <div class="flex flex-col gap-1.5">
            <div class="flex items-center gap-1.5 text-xs">
                <select class="control w-auto" aria-label="Lookup" bind:value={kind}>
                    <option value="spline">spline</option>
                    <option value="interp">interp</option>
                </select>
                <select class="control w-auto" aria-label="Value column" bind:value={valueColumn}>
                    {#each table.columns as column, c (c)}
                        <option value={c}>{column}</option>
                    {/each}
                </select>
                <span class="text-muted">along</span>
                <select class="control w-auto" aria-label="Key column" bind:value={keyColumn}>
                    {#each table.columns as column, c (c)}
                        <option value={c} disabled={!table.keys[c]}>{column}</option>
                    {/each}
                </select>
            </div>
            {#if plot}
                <svg
                    width={WIDTH}
                    height={HEIGHT}
                    class="bg-inset rounded"
                    role="img"
                    aria-label="{kind} of {table.columns[valueColumn]} along {table.columns[
                        keyColumn
                    ]}">
                    <path d={plot.path} fill="none" stroke="var(--c-accent)" stroke-width="1.5" />
                    {#each plot.dots as [cx, cy], i (i)}
                        <circle {cx} {cy} r="2.5" fill="var(--c-fg)" />
                    {/each}
                </svg>
                <span class="text-faint text-xs">{plot.range}</span>
            {:else}
                <p class="text-muted w-80 text-xs">
                    Choose a key column that rises or falls throughout, and a value column of
                    numbers, to draw the lookup.
                </p>
            {/if}
        </div>
    </div>
</section>
