<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import save from '@iconify-icons/lucide/save';
    import x from '@iconify-icons/lucide/x';
    import refresh from '@iconify-icons/lucide/refresh-cw';
    import { goto } from '$app/navigation';
    import * as api from '$lib/generated/editor/api';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import RunButton from './RunButton.svelte';
    import { page } from '$app/state';
    import { showsGeometry } from '$lib/sections';
    import panelOpen from '@iconify-icons/lucide/panel-top-open';
    import panelClose from '@iconify-icons/lucide/panel-top-close';
    import undoIcon from '@iconify-icons/lucide/undo-2';
    import redoIcon from '@iconify-icons/lucide/redo-2';
    import { projectHistory, redo, undo } from '$lib/state/history.svelte';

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
        await run(null, () => edits.setName(store, trimmed));
    }

    function saveProject() {
        return run('save', async () => {
            await api.saveProject(store.id);
            saved = true;
            setTimeout(() => (saved = false), 1500);
        });
    }

    async function close() {
        if (!details.unsaved) {
            await run('close', async () => {
                await api.closeProject(store.id);
                await goto('/');
            });
            return;
        }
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

    const history = $derived(projectHistory(store.id));
    const lastStep = $derived(history.past.at(-1));
    const nextStep = $derived(history.future.at(-1));

    const travel = (step: (project: string) => Promise<void>) => run(null, () => step(store.id));

    /** Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y, except where text is being typed. */
    function onkeydown(event: KeyboardEvent) {
        if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
        const target = event.target as HTMLElement | null;
        if (target?.closest('input, textarea, select, [contenteditable]')) return;
        const key = event.key.toLowerCase();
        if (key === 'z' && !event.shiftKey) void travel(undo);
        else if ((key === 'z' && event.shiftKey) || key === 'y') void travel(redo);
        else return;
        event.preventDefault();
    }

    const button = 'btn btn-ghost';

    const dimensionNames = {
        one: 'One-dimensional',
        two: 'Two-dimensional',
        three: 'Three-dimensional'
    };
    const dimensionBadges = { one: '1D', two: '2D', three: '3D' };
</script>

<svelte:window {onkeydown} />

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

    <span
        class="text-faint rounded border border-current/30 px-1 text-[10px] font-medium"
        title="{dimensionNames[details.domain.dimension]} project · revision {details.revision}">
        {dimensionBadges[details.domain.dimension]}
    </span>
    {#if showsGeometry(page.params.section)}
        <button
            type="button"
            class={[button, 'px-1.5', ui.geometryOpen ? 'text-accent' : 'text-muted']}
            aria-pressed={ui.geometryOpen}
            title={ui.geometryOpen ? 'Hide the geometry' : 'Show the geometry'}
            aria-label="Geometry"
            onclick={() => (ui.geometryOpen = !ui.geometryOpen)}>
            <Icon icon={ui.geometryOpen ? panelClose : panelOpen} class="size-4" />
        </button>
    {/if}

    {#if error}
        <span class="text-danger truncate text-xs" title={error}>{error}</span>
    {/if}

    <div class="ml-auto flex items-center gap-1">
        <button
            type="button"
            class={[button, 'px-1.5']}
            title={lastStep ? `Undo ${lastStep.label} (Ctrl+Z)` : 'Nothing to undo'}
            aria-label="Undo"
            disabled={!lastStep || history.busy}
            onclick={() => travel(undo)}>
            <Icon icon={undoIcon} class="size-4" />
        </button>
        <button
            type="button"
            class={[button, 'mr-2 px-1.5']}
            title={nextStep ? `Redo ${nextStep.label} (Ctrl+Shift+Z)` : 'Nothing to redo'}
            aria-label="Redo"
            disabled={!nextStep || history.busy}
            onclick={() => travel(redo)}>
            <Icon icon={redoIcon} class="size-4" />
        </button>
        <span
            class={[
                'mr-2 hidden text-xs whitespace-nowrap lg:inline',
                store.dirty ? 'text-warn' : 'text-muted'
            ]}>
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
            class={['btn', store.dirty || store.model == null ? 'btn-primary' : 'btn-secondary']}
            title={store.model == null
                ? 'No model yet'
                : store.dirty
                  ? 'Edits not in the model'
                  : 'Model up to date'}
            disabled={busy !== null}
            onclick={updateModel}>
            <Icon icon={refresh} class={['size-3.5', busy === 'update' && 'animate-spin']} />
            Update model
        </button>
        <RunButton {store} />
        <button
            type="button"
            class={button}
            title={details.unsaved ? 'Save to the project file' : 'Nothing to save'}
            disabled={busy !== null || !details.unsaved}
            onclick={saveProject}>
            <Icon icon={save} class="size-3.5" />
            {saved ? 'Saved' : 'Save'}
        </button>
        <button type="button" class={button} disabled={busy !== null} onclick={close}>
            <Icon icon={x} class="size-3.5" />
            Close
        </button>
    </div>
</div>
