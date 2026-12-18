<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import gear from '@iconify-icons/lucide/settings';
    import cpu from '@iconify-icons/lucide/cpu';
    import x from '@iconify-icons/lucide/x';
    import { closeProject } from '$lib/closeProject';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import { page } from '$app/state';
    import { openProjects } from '$lib/state/projects.svelte';
    import ConnectionIndicator from './ConnectionIndicator.svelte';

    const current = $derived(page.params.id);

    async function close(project: { id: string; name: string; unsaved: boolean }) {
        try {
            await closeProject(project.id, project.name, project.unsaved);
        } catch (failure) {
            await ask(`‘${project.name}’ did not close`, errorMessage(failure), [
                { label: 'OK', value: 'ok', tone: 'primary' }
            ]);
        }
    }
</script>

<header class="border-line bg-panel flex h-10 shrink-0 items-stretch gap-3 border-b pr-2 pl-3">
    <a href="/" class="flex items-center gap-2 font-semibold tracking-tight">
        <svg viewBox="0 0 32 32" class="text-fg size-5" aria-hidden="true">
            <path
                d="M4 16c3 0 3-8 6-8s3 16 6 16 3-12 6-12 3 6 6 6"
                fill="none"
                stroke="currentColor"
                stroke-width="2.5"
                stroke-linecap="round" />
        </svg>
        Odezva
    </a>

    <nav class="flex min-w-0 flex-1 items-stretch overflow-x-auto" aria-label="Open projects">
        {#each openProjects() as project (project.id)}
            <div
                class={[
                    'group text-muted hover:text-fg flex max-w-60 items-center transition-colors',
                    project.id === current && 'text-fg shadow-[inset_0_-2px_0_var(--c-accent)]'
                ]}>
                <a
                    href="/projects/{project.id}"
                    class="flex min-w-0 items-center gap-2 self-stretch pl-3"
                    aria-current={project.id === current ? 'page' : undefined}>
                    <span class="truncate">{project.name}</span>
                    {#if project.dirty}
                        <span
                            class="bg-accent size-1.5 shrink-0 rounded-full"
                            title="Edits not in the model yet">
                        </span>
                    {/if}
                </a>
                <button
                    type="button"
                    class={[
                        'hover:bg-hover hover:text-fg mx-1 rounded p-0.5',
                        project.id === current ? 'opacity-70' : 'opacity-0 group-hover:opacity-70',
                        'focus-visible:opacity-100'
                    ]}
                    title="Close {project.name}"
                    aria-label="Close {project.name}"
                    onclick={() => close(project)}>
                    <Icon icon={x} class="size-3.5" />
                </button>
            </div>
        {/each}
        <a
            href="/"
            class="text-muted hover:bg-hover hover:text-fg flex items-center px-2"
            title="Open or create a project">
            <Icon icon={plus} class="size-4" />
        </a>
    </nav>

    <div class="flex items-center gap-2">
        <ConnectionIndicator />
        <a
            href="/solvers"
            class={[
                'hover:bg-hover hover:text-fg rounded p-1.5',
                page.url.pathname === '/solvers' ? 'text-accent' : 'text-muted'
            ]}
            title="Solvers"
            aria-label="Solvers">
            <Icon icon={cpu} class="size-4" />
        </a>
        <a
            href="/settings"
            class={[
                'hover:bg-hover hover:text-fg rounded p-1.5',
                page.url.pathname === '/settings' ? 'text-accent' : 'text-muted'
            ]}
            title="Settings"
            aria-label="Settings">
            <Icon icon={gear} class="size-4" />
        </a>
    </div>
</header>
