<script lang="ts">
    import * as edits from '$lib/edits';
    import Icon from '@iconify/svelte';
    import save from '@iconify-icons/lucide/save';
    import x from '@iconify-icons/lucide/x';
    import refresh from '@iconify-icons/lucide/refresh-cw';
    import * as api from '$lib/generated/editor/api';
    import { errorMessage } from '$lib/api/fetch';
    import { closeProject } from '$lib/closeProject';
    import { ui } from '$lib/state/ui.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import RunButton from './RunButton.svelte';
    import undoIcon from '@iconify-icons/lucide/undo-2';
    import redoIcon from '@iconify-icons/lucide/redo-2';
    import { projectHistory, redo, undo } from '$lib/state/history.svelte';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { ok } from '$lib/api/fetch';
    import { refreshSaved, savedFolders, savedProjects } from '$lib/state/saved.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    let name = $state('');
    let renaming = $state(false);
    let busy = $state<'save' | 'saveAs' | 'close' | 'update' | null>(null);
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

    /** The Save as form: the copy's name and folder, open while set. */
    let copy = $state<{ name: string; folder: string } | null>(null);

    function openSaveAs() {
        const own = savedProjects().find((project) => project.id === store.id)?.folder ?? '';
        copy = { name: `${details.name} copy`, folder: own };
    }

    /** Saves the project as it is now as a new one and goes on in the copy;
     * the original's file stays as last saved, and it closes. */
    function saveAs(event: SubmitEvent) {
        event.preventDefault();
        const request = copy;
        if (!request || !request.name.trim()) return;
        return run('saveAs', async () => {
            const { data } = ok(
                await api.saveProjectAs(store.id, {
                    name: request.name.trim(),
                    folder: request.folder
                })
            );
            copy = null;
            const original = store.id;
            // On the same page of the copy.
            await goto(page.url.pathname.replace(original, data.id));
            await api.closeProject(original);
            void refreshSaved();
        });
    }

    function close() {
        return run('close', async () => {
            await closeProject(store.id, details.name, details.unsaved);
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

    /** Ctrl+S saves, anywhere; Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y, except where text is being typed. */
    function onkeydown(event: KeyboardEvent) {
        // Esc closes the Save as form wherever the focus is.
        if (event.key === 'Escape' && copy) {
            event.preventDefault();
            copy = null;
            return;
        }
        if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
        if (event.key.toLowerCase() === 's' && !event.shiftKey) {
            event.preventDefault();
            if (details.unsaved && busy === null) saveProject();
            return;
        }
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
                Not checked yet
            {:else if store.dirty}
                Edits not checked
            {:else}
                Checked
            {/if}
        </span>
        <button
            type="button"
            class={['btn', store.dirty || store.model == null ? 'btn-primary' : 'btn-secondary']}
            title="Check the whole project for anything that would stop a run, and show your edits in the view, the mesh and the issues. Runs do not need it: a run always takes the project as it is now."
            disabled={busy !== null}
            onclick={updateModel}>
            <Icon icon={refresh} class={['size-3.5', busy === 'update' && 'animate-spin']} />
            Check project
        </button>
        <RunButton {store} />
        <button
            type="button"
            class={button}
            title={details.unsaved ? 'Save to the project file (Ctrl+S)' : 'Nothing to save'}
            disabled={busy !== null || !details.unsaved}
            onclick={saveProject}>
            <Icon icon={save} class="size-3.5" />
            {saved ? 'Saved' : 'Save'}
        </button>
        <div class="relative">
            <button
                type="button"
                class={button}
                title="Save the project, as it is now, as a new one, and go on in the copy; this one's file stays as last saved"
                disabled={busy !== null}
                aria-expanded={copy != null}
                onclick={() => (copy ? (copy = null) : openSaveAs())}>
                Save as
            </button>
            {#if copy}
                <form
                    class="border-line bg-panel absolute top-full right-0 z-30 mt-1 grid w-72 grid-cols-1 gap-2 rounded-md border p-3 shadow-lg"
                    aria-label="Save as"
                    onsubmit={saveAs}>
                    <label class="flex min-w-0 flex-col gap-1">
                        <span class="label">Name</span>
                        <!-- svelte-ignore a11y_autofocus -->
                        <input
                            class="control w-full min-w-0"
                            bind:value={copy.name}
                            required
                            autofocus />
                    </label>
                    <label class="flex min-w-0 flex-col gap-1">
                        <span class="label">Folder</span>
                        <select class="control w-full min-w-0" bind:value={copy.folder}>
                            <option value="">Top</option>
                            {#each savedFolders() as path (path)}
                                <option value={path}>{path}</option>
                            {/each}
                        </select>
                    </label>
                    <div class="flex justify-end gap-2">
                        <button type="button" class="btn btn-ghost" onclick={() => (copy = null)}>
                            Cancel
                        </button>
                        <button type="submit" class="btn btn-primary" disabled={busy !== null}>
                            Save
                        </button>
                    </div>
                </form>
            {/if}
        </div>
        <button type="button" class={button} disabled={busy !== null} onclick={close}>
            <Icon icon={x} class="size-3.5" />
            Close
        </button>
    </div>
</div>
