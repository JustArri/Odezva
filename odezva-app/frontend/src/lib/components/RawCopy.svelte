<script lang="ts">
    import Icon from '@iconify/svelte';
    import copyIcon from '@iconify-icons/lucide/copy';
    import pasteIcon from '@iconify-icons/lucide/clipboard-paste';
    import { errorMessage } from '$lib/api/fetch';

    /**
     * Copy and paste a group of inputs as raw JSON, the shape the
     * project's API takes: to move them between projects or entries,
     * or to edit them as text.
     */
    let {
        value,
        paste,
        label
    }: {
        value: unknown;
        /** Replaces the group with what was pasted; throws when it does not fit. */
        paste: (value: unknown) => Promise<unknown>;
        label: string;
    } = $props();

    let note = $state<string | null>(null);
    let error = $state<string | null>(null);
    // Shown when the browser does not let the page read the clipboard.
    let manual = $state<string | null>(null);

    function flash(text: string) {
        note = text;
        setTimeout(() => (note = null), 1500);
    }

    async function copy() {
        error = null;
        try {
            await navigator.clipboard.writeText(JSON.stringify(value, null, 2));
            flash('Copied');
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function apply(text: string) {
        error = null;
        try {
            await paste(JSON.parse(text));
            manual = null;
            flash('Pasted');
        } catch (failure) {
            error =
                failure instanceof SyntaxError
                    ? `Not JSON: ${failure.message}`
                    : errorMessage(failure);
        }
    }

    async function read() {
        let text: string;
        try {
            text = await navigator.clipboard.readText();
        } catch {
            manual = '';
            return;
        }
        await apply(text);
    }
</script>

<span class="inline-flex items-center gap-1">
    <button
        type="button"
        class="btn btn-sm"
        title="Copy the {label} as JSON"
        aria-label="Copy the {label} as JSON"
        onclick={copy}>
        <Icon icon={copyIcon} class="size-3.5" /> Copy
    </button>
    <button
        type="button"
        class="btn btn-sm"
        title="Replace the {label} with JSON from the clipboard"
        aria-label="Paste the {label} as JSON"
        onclick={read}>
        <Icon icon={pasteIcon} class="size-3.5" /> Paste
    </button>
    {#if note}<span class="text-muted text-xs">{note}</span>{/if}
</span>
{#if manual != null}
    <form
        class="grid gap-1"
        onsubmit={(event) => {
            event.preventDefault();
            apply(manual ?? '');
        }}>
        <span class="text-muted text-xs">
            The browser keeps the clipboard from the page: paste the JSON here.
        </span>
        <textarea class="control font-mono text-xs" rows="6" bind:value={manual}></textarea>
        <span class="flex gap-2">
            <button type="submit" class="btn btn-sm btn-primary">Replace the {label}</button>
            <button type="button" class="btn btn-sm" onclick={() => (manual = null)}>Cancel</button>
        </span>
    </form>
{/if}
{#if error}<p class="text-danger text-xs">{error}</p>{/if}
