<script lang="ts" module>
    export type Choice = { label: string; value: string; tone?: 'danger' | 'primary' };
</script>

<script lang="ts">
    let {
        title,
        message,
        choices,
        resolve
    }: {
        title: string;
        message: string;
        /** Buttons in order; Cancel is added last. */
        choices: Choice[];
        /** Called with the chosen value, or `null` for Cancel. */
        resolve: (value: string | null) => void;
    } = $props();

    let dialog: HTMLDialogElement;

    $effect(() => {
        dialog.showModal();
    });

    function choose(value: string | null) {
        dialog.close();
        resolve(value);
    }
</script>

<dialog
    bind:this={dialog}
    class="border-line bg-panel text-fg m-auto w-full max-w-md rounded-lg border p-5 shadow-xl backdrop:bg-black/40"
    oncancel={(event) => {
        event.preventDefault();
        choose(null);
    }}>
    <h2 class="text-base font-semibold">{title}</h2>
    <p class="text-muted mt-2 whitespace-pre-line">{message}</p>
    <div class="mt-5 flex justify-end gap-2">
        <button
            type="button"
            class="text-muted hover:bg-hover hover:text-fg rounded px-3 py-1.5"
            onclick={() => choose(null)}>
            {choices.length ? 'Cancel' : 'Close'}
        </button>
        {#each choices as choice (choice.value)}
            <button
                type="button"
                class={[
                    'rounded px-3 py-1.5',
                    choice.tone === 'danger' && 'bg-danger text-white hover:opacity-90',
                    choice.tone === 'primary' && 'bg-accent text-on-accent hover:opacity-90',
                    !choice.tone && 'border-line hover:bg-hover border'
                ]}
                onclick={() => choose(choice.value)}>
                {choice.label}
            </button>
        {/each}
    </div>
</dialog>
