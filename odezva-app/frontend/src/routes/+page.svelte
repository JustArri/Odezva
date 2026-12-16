<script lang="ts">
    import { goto } from '$app/navigation';
    import * as api from '$lib/generated/editor/api';
    import { errorMessage } from '$lib/api/fetch';
    import { openProjects, projectsLoaded } from '$lib/state/projects.svelte';
    import { refreshSaved, savedProjects, savedStatus } from '$lib/state/saved.svelte';
    import { editor } from '$lib/state/connection.svelte';
    import { ask } from '$lib/state/dialog.svelte';
    import NewProjectForm from '$lib/components/NewProjectForm.svelte';

    let busy = $state<string | null>(null);
    let error = $state<string | null>(null);

    const isOpen = (id: string) => openProjects().some((project) => project.id === id);

    async function open(id: string) {
        busy = id;
        error = null;
        try {
            if (!isOpen(id)) await api.openSavedProject(id);
            await goto(`/projects/${id}`);
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = null;
        }
    }

    async function remove(id: string, name: string) {
        const answer = await ask(
            'Delete saved project?',
            `“${name}” will be deleted from disk. This cannot be undone.`,
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer !== 'delete') return;
        busy = id;
        error = null;
        try {
            await api.deleteSavedProject(id);
            await refreshSaved();
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = null;
        }
    }
</script>

<svelte:head>
    <title>Projects · Odezva</title>
</svelte:head>

<div class="relative min-h-0 flex-1 [scrollbar-gutter:stable] overflow-auto">
    <div class="mx-auto grid w-full max-w-5xl gap-8 p-8 lg:grid-cols-[1fr_22rem]">
        <div class="grid content-start gap-8">
            <section>
                <h2 class="eyebrow">Open</h2>
                {#if editor.status === 'offline'}
                    <p class="text-muted mt-3">The project editor is unreachable; retrying.</p>
                {:else if !projectsLoaded()}
                    <p class="text-muted mt-3">Loading…</p>
                {:else if openProjects().length === 0}
                    <p class="text-muted mt-3">No project is open.</p>
                {:else}
                    <ul class="mt-3 grid gap-2 sm:grid-cols-2">
                        {#each openProjects() as project (project.id)}
                            <li>
                                <a
                                    href="/projects/{project.id}"
                                    class="border-line bg-raised hover:border-line-strong block rounded-lg border px-4 py-3">
                                    <div class="font-medium">{project.name}</div>
                                    <div class="text-muted mt-0.5 text-xs">
                                        revision {project.revision}{project.dirty
                                            ? ' · model outdated'
                                            : ''}
                                    </div>
                                </a>
                            </li>
                        {/each}
                    </ul>
                {/if}
            </section>

            <section>
                <h2 class="eyebrow">Saved</h2>
                {#if error}
                    <p class="text-danger mt-3 text-xs">{error}</p>
                {/if}
                {#if savedStatus().error}
                    <p class="text-danger mt-3">{savedStatus().error}</p>
                {:else if !savedStatus().loaded}
                    <p class="text-muted mt-3">Loading…</p>
                {:else if savedProjects().length === 0}
                    <p class="text-muted mt-3">Nothing saved yet.</p>
                {:else}
                    <ul class="divide-line border-line bg-raised mt-3 divide-y rounded-lg border">
                        {#each savedProjects() as saved (saved.id)}
                            {@const open_ = isOpen(saved.id)}
                            <li class="flex items-center gap-3 px-4 py-2">
                                <div class="min-w-0 flex-1">
                                    <div class={['truncate', !saved.name && 'text-danger']}>
                                        {saved.name ?? 'Unreadable project file'}
                                    </div>
                                    {#if saved.error}
                                        <div
                                            class="text-muted truncate text-xs"
                                            title={saved.error}>
                                            {saved.error}
                                        </div>
                                    {/if}
                                    <div class="text-faint truncate font-mono text-xs">
                                        {saved.id}
                                    </div>
                                </div>
                                {#if saved.name}
                                    <button
                                        type="button"
                                        class="btn btn-secondary"
                                        disabled={busy === saved.id}
                                        onclick={() => open(saved.id)}>
                                        {open_ ? 'Show' : 'Open'}
                                    </button>
                                {/if}
                                <button
                                    type="button"
                                    class="btn btn-danger"
                                    disabled={open_ || busy === saved.id}
                                    title={open_ ? 'Close the project to delete it' : undefined}
                                    onclick={() => remove(saved.id, saved.name ?? saved.id)}>
                                    Delete
                                </button>
                            </li>
                        {/each}
                    </ul>
                {/if}
            </section>
        </div>

        <section>
            <h2 class="eyebrow">New project</h2>
            <div class="mt-3"><NewProjectForm /></div>
        </section>
    </div>
</div>
