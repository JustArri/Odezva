<script lang="ts" module>
    export type Choice = { label: string; value: string; tone?: 'danger' | 'primary' };
</script>

<script lang="ts">
    import Icon from '@iconify/svelte';
    import alert from '@iconify-icons/lucide/triangle-alert';
    import info from '@iconify-icons/lucide/info';

    let {
        title,
        message,
        choices,
        resolve
    }: {
        title: string;
        message: string;

        /** Buttons in order; Cancel is added first. */
        choices: Choice[];

        /** Called with the chosen value, or `null` for Cancel. */
        resolve: (value: string | null) => void;
    } = $props();

    let dialog: HTMLDialogElement;

    const danger = $derived(choices.some((choice) => choice.tone === 'danger'));

    // What Enter picks: the primary choice, else the last one; with no
    // choices, Close.
    const confirm = $derived(
        choices.find((choice) => choice.tone === 'primary') ?? choices.at(-1) ?? null
    );

    $effect(() => {
        dialog.showModal();
        dialog.querySelector<HTMLButtonElement>('[data-confirm]')?.focus();
    });

    let answered = false;
    function choose(value: string | null) {
        if (answered) return;
        answered = true;
        dialog.close();
        resolve(value);
    }

    // Enter confirms and Escape cancels. Handled here rather than left to the
    // browser, which skips the cancel event for a dialog opened without a
    // user gesture. A held key's repeats don't answer.
    function keydown(event: KeyboardEvent) {
        if (event.key === 'Escape') {
            event.preventDefault();
            choose(null);
        } else if (event.key === 'Enter') {
            event.preventDefault();
            if (event.repeat) return;
            const focused = event.target;
            if (focused instanceof HTMLButtonElement && dialog.contains(focused)) focused.click();
            else choose(confirm?.value ?? null);
        }
    }

    // Only a press that starts and ends on the backdrop cancels, not a text
    // selection dragged out of the dialog.
    let pressedBackdrop = false;
</script>

<dialog
    bind:this={dialog}
    class="modal border-line bg-panel text-fg m-auto w-full max-w-md rounded-xl border p-0 shadow-2xl backdrop:bg-black/40 backdrop:backdrop-blur-[2px]"
    aria-labelledby="dialog-title"
    onpointerdown={(event) => (pressedBackdrop = event.target === dialog)}
    onclick={(event) => {
        if (pressedBackdrop && event.target === dialog) choose(null);
    }}
    onkeydown={keydown}
    oncancel={(event) => {
        event.preventDefault();
        choose(null);
    }}
    onclose={() => choose(null)}>
    <div class="flex gap-3.5 p-5">
        <div
            class={[
                'flex size-9 shrink-0 items-center justify-center rounded-full',
                danger ? 'bg-danger-soft text-danger' : 'bg-accent-soft text-accent'
            ]}>
            <Icon icon={danger || !choices.length ? alert : info} class="size-[18px]" />
        </div>
        <div class="min-w-0 pt-1.5">
            <h2 id="dialog-title" class="text-base leading-tight font-semibold">{title}</h2>
            <p class="text-muted mt-2 break-words whitespace-pre-line">{message}</p>
        </div>
    </div>
    <div class="border-line bg-inset/60 flex justify-end gap-2 rounded-b-xl border-t px-5 py-3">
        <button
            type="button"
            data-confirm={!confirm || undefined}
            class="btn btn-ghost"
            onclick={() => choose(null)}>
            {choices.length ? 'Cancel' : 'Close'}
        </button>
        {#each choices as choice (choice.value)}
            <button
                type="button"
                data-confirm={choice === confirm || undefined}
                class={[
                    'btn',
                    choice.tone === 'danger' && 'btn-destructive',
                    choice.tone === 'primary' && 'btn-primary',
                    !choice.tone && 'btn-secondary'
                ]}
                onclick={() => choose(choice.value)}>
                {choice.label}
            </button>
        {/each}
    </div>
</dialog>
