<script lang="ts">
    import type { ExprInfo } from '$lib/generated/models';
    import { errorMessage } from '$lib/api/fetch';
    import ExprInput from './ExprInput.svelte';

    let {
        label,
        info,
        unit = '',
        fallback,
        initial,
        commit
    }: {
        label: string;
        /** The field, or nothing when the default applies. */
        info: ExprInfo | undefined;
        unit?: string;
        /** What applies without a value, such as “the port medium's impedance”. */
        fallback: string;
        /** The expression a new value starts from. */
        initial: string;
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

<div class="flex flex-col gap-1">
    <div class="flex items-baseline gap-2">
        <span class="text-muted text-xs">{label}</span>
        <button
            type="button"
            class="text-accent ml-auto text-xs hover:underline"
            onclick={() => send(info ? undefined : initial)}>
            {info ? 'Use default' : 'Set a value'}
        </button>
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
