<script lang="ts">
    import { openProjects, projectsLoaded } from '$lib/state/projects.svelte';
    import { connection } from '$lib/state/connection.svelte';
</script>

<svelte:head>
    <title>Projects · Odezva</title>
</svelte:head>

<div class="mx-auto w-full max-w-4xl overflow-auto p-8">
    <h1 class="text-xl font-semibold tracking-tight">Projects</h1>

    <section class="mt-6">
        <h2 class="text-muted text-xs font-medium tracking-wide uppercase">Open</h2>
        {#if connection.status === 'offline'}
            <p class="text-muted mt-3">The server is unreachable; retrying.</p>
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
                            class="border-line bg-raised hover:border-line-strong block rounded border px-4 py-3">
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
</div>
