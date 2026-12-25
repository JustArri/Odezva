<script lang="ts">
    import { openProjects, projectsLoaded } from '$lib/state/projects.svelte';
    import { editor } from '$lib/state/connection.svelte';
    import NewProjectForm from '$lib/components/NewProjectForm.svelte';
    import SavedProjects from '$lib/components/SavedProjects.svelte';
</script>

<svelte:head>
    <title>Projects · Odezva</title>
</svelte:head>

<div class="relative min-h-0 flex-1 [scrollbar-gutter:stable] overflow-auto">
    <div class="mx-auto grid w-full max-w-5xl gap-8 p-8 lg:grid-cols-[minmax(0,1fr)_22rem]">
        <div class="grid min-w-0 grid-cols-1 content-start gap-8">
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

            <SavedProjects />
        </div>

        <section>
            <h2 class="eyebrow">New project</h2>
            <div class="mt-3"><NewProjectForm /></div>
        </section>
    </div>
</div>
