<script lang="ts">
    import Icon from '@iconify/svelte';
    import save from '@iconify-icons/lucide/save';
    import x from '@iconify-icons/lucide/x';
    import refresh from '@iconify-icons/lucide/refresh-cw';
    import { goto } from '$app/navigation';
    import * as api from '$lib/generated/api';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import RunButton from './RunButton.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    let name = $state('');
    let renaming = $state(false);
    let busy = $state<'save' | 'close' | 'update' | null>(null);
    let saved = $state(false);
    let error = $state<string | null>(null);

    $effect(() => {
        if (!renaming) name = details.name;
    });

    async function run(action: typeof busy, work: () => Promise<unknown>) {
        busy = action;
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = null;
        }
    }

    async function rename() {
        renaming = false;
        const trimmed = name.trim();
        if (!trimmed || trimmed === details.name) {
            name = details.name;
            return;
        }
        await run(null, () => api.setName(store.id, trimmed));
    }

    function saveProject() {
        return run('save', async () => {
            await api.saveProject(store.id);
            saved = true;
            setTimeout(() => (saved = false), 1500);
        });
    }

    async function close() {
        const answer = await ask(
            `Close ‘${details.name}’?`,
            'Edits since the last save are lost unless you save first.',
            [
                { label: 'Close without saving', value: 'discard', tone: 'danger' },
                { label: 'Save and close', value: 'save', tone: 'primary' }
            ]
        );
        if (!answer) return;
        await run('close', async () => {
            if (answer === 'save') await api.saveProject(store.id);
            await api.closeProject(store.id);
            await goto('/');
        });
    }

    function updateModel() {
        return run('update', async () => {
            await api.updateModel(store.id);
            // The model's issues are the point of updating.
            ui.bottomTab = 'issues';
        });
    }

    const button =
        'inline-flex items-center gap-1.5 rounded px-2.5 py-1 hover:bg-hover disabled:opacity-50';
</script>

<div class="border-line bg-panel flex h-10 shrink-0 items-center gap-3 border-b px-3">
    <input
        class="hover:border-line focus:border-accent w-64 min-w-0 rounded border border-transparent bg-transparent px-1.5 py-0.5 font-medium outline-none"
        aria-label="Project name"
        bind:value={name}
        oninput={() => (renaming = true)}
        onblur={rename}
        onkeydown={(event) => {
            if (event.key === 'Enter') event.currentTarget.blur();
            if (event.key === 'Escape') {
                name = details.name;
                renaming = false;
                event.currentTarget.blur();
            }
        }} />

    <span class="text-faint text-xs">1D · revision {details.revision}</span>

    {#if error}
        <span class="text-danger truncate text-xs" title={error}>{error}</span>
    {/if}

    <div class="ml-auto flex items-center gap-1">
        <span class={['mr-2 text-xs', store.dirty ? 'text-warn' : 'text-muted']}>
            {#if store.model == null}
                No model yet
            {:else if store.dirty}
                Edits not in the model
            {:else}
                Model up to date
            {/if}
        </span>
        <button
            type="button"
            class={[
                button,
                store.dirty || store.model == null
                    ? 'bg-accent text-on-accent hover:bg-accent hover:opacity-90'
                    : 'border-line border'
            ]}
            disabled={busy !== null}
            onclick={updateModel}>
            <Icon icon={refresh} class={['size-3.5', busy === 'update' && 'animate-spin']} />
            Update model
        </button>
        <RunButton {store} />
        <button type="button" class={button} disabled={busy !== null} onclick={saveProject}>
            <Icon icon={save} class="size-3.5" />
            {saved ? 'Saved' : 'Save'}
        </button>
        <button type="button" class={button} disabled={busy !== null} onclick={close}>
            <Icon icon={x} class="size-3.5" />
            Close
        </button>
    </div>
</div>
