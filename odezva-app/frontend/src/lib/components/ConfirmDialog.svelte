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
    let cancelButton: HTMLButtonElement;

    const danger = $derived(choices.some((choice) => choice.tone === 'danger'));

    $effect(() => {
        dialog.showModal();
        // A destructive choice is never the default; Enter then cancels.
        const primary = dialog.querySelector<HTMLButtonElement>('[data-primary]');
        (danger ? cancelButton : (primary ?? cancelButton)).focus();
    });

    function choose(value: string | null) {
        dialog.close();
        resolve(value);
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
    oncancel={(event) => {
        event.preventDefault();
        choose(null);
    }}>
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
            bind:this={cancelButton}
            type="button"
            class="btn btn-ghost"
            onclick={() => choose(null)}>
            {choices.length ? 'Cancel' : 'Close'}
        </button>
        {#each choices as choice (choice.value)}
            <button
                type="button"
                data-primary={choice.tone === 'primary' || undefined}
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
