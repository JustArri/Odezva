<script lang="ts">
    import type { ExprInfo } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import ExprInput from './ExprInput.svelte';
    import UnitSymbol from './UnitSymbol.svelte';
    import Icon from '@iconify/svelte';
    import x from '@iconify-icons/lucide/x';
    import Help from './Help.svelte';
    import type { Snippet } from 'svelte';

    let {
        label,
        symbol,
        info,
        unit = '',
        fallback,
        initial,
        clearLabel = 'Use default',
        help,
        commit
    }: {
        /** What the field means, under a help icon after the label. */
        help?: Snippet;
        label: string;
        /** A symbol after the label, as its base and its subscript. */
        symbol?: [string, string];
        /** The field, or nothing when the default applies. */
        info: ExprInfo | undefined;
        unit?: string;
        /** What applies without a value, such as “the port medium's impedance”. */
        fallback: string;
        /** The expression a new value starts from. */
        initial: string;
        /** The action that drops the value. */
        clearLabel?: string;
        /** Sends an expression, or `undefined` for the default. */
        commit: (expression: string | undefined) => Promise<unknown>;
    } = $props();

    let error = $state<string | null>(null);

    async function send(expression: string | undefined) {
        error = null;
        try {
            await commit(expression);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<div class="flex min-w-0 flex-col gap-1">
    <div class="flex min-w-0 items-center gap-1">
        <span class="label truncate" title={label}>
            {label}
            {#if symbol}
                (<UnitSymbol base={symbol[0]} sub={symbol[1]} />)
            {/if}
        </span>
        {#if help}
            <Help title={label}>{@render help()}</Help>
        {/if}
        {#if info}
            <button
                type="button"
                class="text-muted hover:text-danger hover:bg-danger-soft ml-auto shrink-0 rounded p-0.5"
                title={clearLabel}
                aria-label={clearLabel}
                onclick={() => send(undefined)}>
                <Icon icon={x} class="size-3.5" />
            </button>
        {:else}
            <button
                type="button"
                class="text-accent ml-auto shrink-0 text-xs whitespace-nowrap hover:underline"
                onclick={() => send(initial)}>
                Set
            </button>
        {/if}
    </div>
    {#if info}
        <ExprInput {info} {unit} {commit} />
    {:else}
        <div class="border-line text-muted rounded border border-dashed px-2 py-1">{fallback}</div>
    {/if}
    {#if error}
        <span class="text-danger text-xs">{error}</span>
    {/if}
</div>
