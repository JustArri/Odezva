<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import { errorMessage } from '$lib/api/fetch';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import TableCard from './TableCard.svelte';
    import Help from './Help.svelte';

    let { store }: { store: ProjectStore } = $props();

    const tables = $derived(store.details?.tables ?? []);
    let name = $state('');
    let columns = $state('x, y');
    let addError = $state<string | null>(null);

    async function add(event: SubmitEvent) {
        event.preventDefault();
        addError = null;
        const names = columns
            .split(/[\s,;]+/)
            .map((column) => column.trim())
            .filter(Boolean);
        try {
            // Two rows to start: the first column 0 and 1, the rest 0.
            await edits.tables.create(store, {
                name: name.trim(),
                description: '',
                columns: names,
                rows: [0, 1].map((key) => names.map((_, c) => (c === 0 ? `${key}` : '0')))
            });
            name = '';
        } catch (error) {
            addError = errorMessage(error);
        }
    }
</script>

<div class="flex max-w-5xl flex-col gap-3">
    <div class="flex items-center gap-3">
        <span class="label">{tables.length} {tables.length === 1 ? 'table' : 'tables'}</span>
        <Help title="Tables">
            <p>
                A named grid of expressions that fields read two columns at a time:
                <code>interp(x, t.key, t.value)</code>
                joins the rows by straight lines,
                <code>spline(x, t.key, t.value)</code>
                by a smooth curve through every row.
            </p>
            <ul>
                <li>A cell may name parameters, so a sweep or optimization moves it.</li>
                <li>
                    The key column must rise or fall throughout; outside its range a lookup is an
                    error.
                </li>
                <li>
                    <em>Edit as text</em>
                    takes rows pasted from a spreadsheet.
                </li>
            </ul>
        </Help>
    </div>
    {#each tables as table (table.id)}
        <TableCard {store} {table} />
    {:else}
        <p class="text-muted">No tables yet.</p>
    {/each}

    <form class="flex flex-wrap items-center gap-2" onsubmit={add}>
        <input
            class="control w-40 font-mono text-[13px]"
            placeholder="name"
            aria-label="New table name"
            spellcheck="false"
            autocomplete="off"
            bind:value={name} />
        <input
            class="control w-48 font-mono text-[13px]"
            aria-label="New table columns"
            title="Column names, such as x, w"
            spellcheck="false"
            autocomplete="off"
            bind:value={columns} />
        <button
            type="submit"
            class="btn btn-primary size-8 px-0"
            title="Add the table, two rows to fill in"
            aria-label="Add the table"
            disabled={!name.trim()}>
            <Icon icon={plus} class="size-4" />
        </button>
    </form>
    {#if addError}
        <p class="text-danger -mt-2 text-xs">{addError}</p>
    {/if}
</div>
