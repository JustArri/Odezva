<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import { page } from '$app/state';
    import { openProjects } from '$lib/state/projects.svelte';
    import ConnectionIndicator from './ConnectionIndicator.svelte';
    import ThemeToggle from './ThemeToggle.svelte';

    const current = $derived(page.params.id);
</script>

<header class="border-line bg-panel flex h-10 shrink-0 items-stretch gap-3 border-b pr-2 pl-3">
    <a href="/" class="flex items-center gap-2 font-semibold tracking-tight">
        <img src="/favicon.svg" alt="" class="size-5" />
        Odezva
    </a>

    <nav class="flex min-w-0 flex-1 items-stretch overflow-x-auto" aria-label="Open projects">
        {#each openProjects() as project (project.id)}
            <a
                href="/projects/{project.id}"
                class={[
                    'border-line text-muted hover:bg-hover hover:text-fg flex max-w-56 items-center gap-2 border-r px-3 first:border-l',
                    project.id === current &&
                        'bg-canvas text-fg shadow-[inset_0_-2px_0_var(--c-accent)]'
                ]}
                aria-current={project.id === current ? 'page' : undefined}>
                <span class="truncate">{project.name}</span>
                {#if project.dirty}
                    <span
                        class="bg-warn size-1.5 shrink-0 rounded-full"
                        title="Edits not in the model yet">
                    </span>
                {/if}
            </a>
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
        <ThemeToggle />
    </div>
</header>
