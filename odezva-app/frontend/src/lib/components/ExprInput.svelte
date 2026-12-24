<script lang="ts">
    import Help from './Help.svelte';
    import type { Snippet } from 'svelte';
    import { tick } from 'svelte';
    import type { ExprInfo } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { formatNumber } from '$lib/units';
    import { complete, variableNames, type Completion } from '$lib/expressions';
    import { projectContext } from '$lib/state/context';

    let {
        info: given,
        unit = '',
        label,
        name,
        exclude,
        help,
        commit
    }: {
        /** What the field means, under a help icon after the label. */
        help?: Snippet;
        /**
         * The field as the server last reported it; absent, as an anchored
         * point's missing offset is, 0.
         */
        info: ExprInfo | undefined;
        /** The unit its value is in, shown after it. */
        unit?: string;
        /** Shown above the field; without it the field fits a table cell. */
        label?: string;
        /** What the field is, for assistive technology, where no label shows. */
        name?: string;
        /** A parameter name not to offer, such as the one being edited. */
        exclude?: string;
        /** Sends a new expression; throws with the server's message. */
        commit: (expression: string) => Promise<unknown>;
    } = $props();

    const ZERO: ExprInfo = { expression: '0', value: { kind: 'value', value: 0 } };
    const info = $derived(given ?? ZERO);
    const project = projectContext();
    const listId = `expr-${Math.random().toString(36).slice(2)}`;

    let input: HTMLInputElement;
    let draft = $state('');
    let editing = $state(false);
    let busy = $state(false);
    let rejected = $state<string | null>(null);
    let cursor = $state(0);
    let focused = $state(false);
    let dismissed = $state(false);
    let selected = $state(0);
    /** Whether Enter sent the text: a rejection then returns the focus. */
    let viaEnter = false;

    $effect(() => {
        if (!editing) draft = info.expression;
    });

    const value = $derived(info.value);
    const suggestions = $derived(
        focused && !dismissed
            ? complete(
                  draft,
                  cursor,
                  project()?.details?.parameters ?? [],
                  exclude,
                  project()?.details?.tables ?? []
              )
            : null
    );

    $effect(() => {
        // A new list starts at its first entry.
        void suggestions;
        selected = 0;
    });

    async function send() {
        if (draft === info.expression) {
            editing = false;
            rejected = null;
            return;
        }
        // Still editing until the answer: a rejected text stays to fix.
        busy = true;
        try {
            await commit(draft);
            rejected = null;
            editing = false;
        } catch (error) {
            rejected = errorMessage(error);
        } finally {
            busy = false;
        }
        if (rejected && viaEnter) {
            await tick();
            input.focus();
        }
        viaEnter = false;
    }

    function accept(item: Completion) {
        if (!suggestions) return;
        const { from, to } = suggestions;
        draft = draft.slice(0, from) + item.insert + draft.slice(to);
        editing = true;
        const position = from + item.insert.length;
        cursor = position;
        queueMicrotask(() => input.setSelectionRange(position, position));
    }

    function track() {
        cursor = input.selectionStart ?? draft.length;
    }

    function keydown(event: KeyboardEvent) {
        const items = suggestions?.items ?? [];
        if (items.length) {
            if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                event.preventDefault();
                const step = event.key === 'ArrowDown' ? 1 : -1;
                selected = (selected + step + items.length) % items.length;
                return;
            }
            if (event.key === 'Tab' || (event.key === 'Enter' && !event.ctrlKey)) {
                event.preventDefault();
                accept(items[selected]);
                return;
            }
            if (event.key === 'Escape') {
                event.preventDefault();
                dismissed = true;
                return;
            }
        }
        if (event.key === 'Enter') {
            viaEnter = true;
            input.blur();
        } else if (event.key === 'Escape') {
            draft = info.expression;
            rejected = null;
            editing = false;
            input.blur();
        }
    }

    const kinds: Record<Completion['kind'], string> = {
        parameter: 'P',
        function: 'f',
        constant: 'c',
        variable: '$',
        table: 'T'
    };
</script>

<div class="flex min-w-0 flex-col gap-1">
    {#if label}
        <div class="flex min-w-0 items-center gap-1">
            <label for={listId + '-input'} class="label">{label}</label>
            {#if help}
                <Help title={label}>{@render help()}</Help>
            {/if}
        </div>
    {/if}
    <div class="relative">
        <div
            class={[
                'control-box flex items-center',
                (rejected || value.kind === 'error') && 'border-danger'
            ]}>
            <input
                bind:this={input}
                id={listId + '-input'}
                class="h-[30px] min-w-[4ch] flex-1 bg-transparent px-2 font-mono text-[13px] outline-none"
                spellcheck="false"
                autocomplete="off"
                role="combobox"
                aria-label={label ?? name}
                aria-expanded={!!suggestions}
                aria-controls={listId}
                aria-autocomplete="list"
                disabled={busy}
                bind:value={draft}
                oninput={() => {
                    editing = true;
                    dismissed = false;
                    track();
                }}
                onclick={track}
                onkeyup={(event) => {
                    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') track();
                }}
                onfocus={() => {
                    focused = true;
                    dismissed = true;
                }}
                onblur={() => {
                    focused = false;
                    send();
                }}
                onkeydown={keydown} />
            <span
                class={[
                    'min-w-0 truncate px-2 text-xs whitespace-nowrap tabular-nums',
                    editing ? 'text-faint' : 'text-muted'
                ]}
                title={value.kind === 'varying'
                    ? `Value at $t = 0, the origin and copy 0: ${formatNumber(value.preview)} ${unit}`
                    : value.kind === 'value'
                      ? `= ${formatNumber(value.value)} ${unit}`
                      : undefined}>
                {#if value.kind === 'value'}
                    = {formatNumber(value.value)} {unit}
                {:else if value.kind === 'varying'}
                    ~ {variableNames(value).join(', ')}
                {:else if value.kind === 'unevaluated'}
                    …
                {/if}
            </span>
        </div>
        {#if suggestions}
            <ul
                id={listId}
                role="listbox"
                class="border-line bg-panel absolute top-full left-0 z-20 mt-1 max-h-64 w-72 overflow-auto rounded border py-1 shadow-lg">
                {#each suggestions.items as item, index (item.kind + item.label)}
                    <li
                        role="option"
                        aria-selected={index === selected}
                        class={[
                            'flex cursor-pointer items-baseline gap-2 px-2 py-0.5',
                            index === selected ? 'bg-accent-soft' : 'hover:bg-hover'
                        ]}
                        onmousedown={(event) => {
                            // Keep the focus in the input.
                            event.preventDefault();
                            accept(item);
                        }}>
                        <span class="text-faint w-3 shrink-0 text-center font-mono text-xs">
                            {kinds[item.kind]}
                        </span>
                        <span class="font-mono text-[13px]">{item.label}</span>
                        <span class="text-muted ml-auto truncate text-xs">{item.detail}</span>
                    </li>
                {/each}
            </ul>
        {/if}
    </div>
    {#if rejected}
        <span class="text-danger text-xs">{rejected}</span>
    {:else if value.kind === 'error' && !editing}
        <span class="text-danger text-xs">{value.message}</span>
    {/if}
</div>
