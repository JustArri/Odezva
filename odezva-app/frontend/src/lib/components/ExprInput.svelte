<script lang="ts">
    import type { ExprInfo } from '$lib/generated/models';
    import { errorMessage } from '$lib/api/fetch';
    import { formatNumber } from '$lib/units';

    let {
        info,
        unit = '',
        label,
        commit
    }: {
        /** The field as the server last reported it. */
        info: ExprInfo;
        /** The unit its value is in, shown after it. */
        unit?: string;
        label: string;
        /** Sends a new expression; throws with the server's message. */
        commit: (expression: string) => Promise<unknown>;
    } = $props();

    let draft = $state('');
    let editing = $state(false);
    let busy = $state(false);
    let rejected = $state<string | null>(null);

    $effect(() => {
        if (!editing) draft = info.expression;
    });

    const value = $derived(info.value);

    async function send() {
        editing = false;
        if (draft === info.expression) {
            rejected = null;
            return;
        }
        busy = true;
        try {
            await commit(draft);
            rejected = null;
        } catch (error) {
            rejected = errorMessage(error);
            editing = true;
        } finally {
            busy = false;
        }
    }

    function keydown(event: KeyboardEvent) {
        if (event.key === 'Enter') {
            (event.currentTarget as HTMLInputElement).blur();
        } else if (event.key === 'Escape') {
            draft = info.expression;
            rejected = null;
            editing = false;
            (event.currentTarget as HTMLInputElement).blur();
        }
    }
</script>

<label class="flex flex-col gap-1">
    <span class="text-muted text-xs">{label}</span>
    <span
        class={[
            'bg-raised focus-within:border-accent flex items-center rounded border',
            rejected || value.kind === 'error' ? 'border-danger' : 'border-line'
        ]}>
        <input
            class="min-w-0 flex-1 bg-transparent px-2 py-1 font-mono text-[13px] outline-none"
            spellcheck="false"
            autocomplete="off"
            disabled={busy}
            bind:value={draft}
            oninput={() => (editing = true)}
            onblur={send}
            onkeydown={keydown} />
        <span class="text-muted shrink-0 px-2 text-xs whitespace-nowrap tabular-nums">
            {#if value.kind === 'value'}
                = {formatNumber(value.value)} {unit}
            {:else if value.kind === 'varying'}
                varies
            {:else if value.kind === 'unevaluated'}
                …
            {/if}
        </span>
    </span>
    {#if rejected}
        <span class="text-danger text-xs">{rejected}</span>
    {:else if value.kind === 'error'}
        <span class="text-danger text-xs">{value.message}</span>
    {/if}
</label>
