<script lang="ts">
    import { tick } from 'svelte';
    import { errorMessage } from '$lib/api/fetch';

    let {
        value,
        label,
        placeholder = '',
        mono = false,
        boxed = false,
        commit
    }: {
        value: string;
        label: string;
        placeholder?: string;
        mono?: boolean;
        /** A bordered form field rather than an in-place table cell. */
        boxed?: boolean;
        /** Sends the new text; throws with the server's message. */
        commit: (value: string) => Promise<unknown>;
    } = $props();

    let input: HTMLInputElement;
    let draft = $state('');
    /** Whether Enter sent the text: a rejection then returns the focus. */
    let viaEnter = false;
    let editing = $state(false);
    let rejected = $state<string | null>(null);

    $effect(() => {
        if (!editing) draft = value;
    });

    async function send() {
        if (draft === value) {
            editing = false;
            rejected = null;
            return;
        }
        try {
            await commit(draft);
            editing = false;
            rejected = null;
        } catch (error) {
            rejected = errorMessage(error);
            if (viaEnter) {
                await tick();
                input.focus();
            }
        }
    }
</script>

<div class="flex min-w-0 flex-col gap-1">
    <input
        bind:this={input}
        class={[
            'hover:border-line focus:border-accent focus:bg-raised focus:ring-accent/15 h-8 w-full min-w-0 rounded-md border bg-transparent px-2 transition-[border-color,box-shadow] outline-none focus:ring-3',
            rejected ? 'border-danger' : boxed ? 'border-line bg-raised' : 'border-transparent',
            mono && 'font-mono text-[13px]'
        ]}
        aria-label={label}
        spellcheck="false"
        autocomplete="off"
        {placeholder}
        bind:value={draft}
        oninput={() => (editing = true)}
        onblur={() => {
            void send().finally(() => (viaEnter = false));
        }}
        onkeydown={(event) => {
            if (event.key === 'Enter') {
                viaEnter = true;
                event.currentTarget.blur();
            }
            if (event.key === 'Escape') {
                draft = value;
                editing = false;
                rejected = null;
                event.currentTarget.blur();
            }
        }} />
    {#if rejected}
        <span class="text-danger text-xs">{rejected}</span>
    {/if}
</div>
