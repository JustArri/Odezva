<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import gear from '@iconify-icons/lucide/settings';
    import cpu from '@iconify-icons/lucide/cpu';
    import x from '@iconify-icons/lucide/x';
    import moreLeft from '@iconify-icons/lucide/move-left';
    import moreRight from '@iconify-icons/lucide/move-right';
    import { closeProject } from '$lib/closeProject';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import { page } from '$app/state';
    import { openProjects } from '$lib/state/projects.svelte';
    import ConnectionIndicator from './ConnectionIndicator.svelte';

    const current = $derived(page.params.id);

    // The tabs scroll with no scrollbar, which would push them up; fades
    // at the ends, with flat arrows above the names, show that more lie
    // beyond.
    let tabs = $state<HTMLElement>();
    let canScrollLeft = $state(false);
    let canScrollRight = $state(false);
    function updateScrollHints() {
        if (!tabs) return;
        canScrollLeft = tabs.scrollLeft > 1;
        canScrollRight = tabs.scrollLeft + tabs.clientWidth < tabs.scrollWidth - 1;
    }
    $effect(() => {
        if (!tabs) return;
        const observer = new ResizeObserver(updateScrollHints);
        observer.observe(tabs);
        for (const child of tabs.children) observer.observe(child);
        updateScrollHints();
        return () => observer.disconnect();
    });
    // A tab opened or closed changes the width; the current one is kept
    // in view.
    $effect(() => {
        void openProjects().map((project) => [project.id, project.name, project.unsaved]);
        const id = current;
        queueMicrotask(() => {
            tabs?.querySelector(`[data-project="${id}"]`)?.scrollIntoView({
                block: 'nearest',
                inline: 'nearest'
            });
            updateScrollHints();
        });
    });
    // A wheel that turns up and down scrolls the row sideways.
    function onwheel(event: WheelEvent) {
        if (!tabs || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
        if (tabs.scrollWidth <= tabs.clientWidth) return;
        event.preventDefault();
        tabs.scrollLeft += event.deltaY;
    }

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

    <div class="relative flex min-w-0 overflow-hidden">
        <nav
            bind:this={tabs}
            class="flex min-w-0 flex-1 [scrollbar-width:none] items-stretch overflow-x-auto [&::-webkit-scrollbar]:hidden"
            aria-label="Open projects"
            onscroll={updateScrollHints}
            {onwheel}>
            {#each openProjects() as project (project.id)}
                <div
                    data-project={project.id}
                    class={[
                        'group text-muted hover:text-fg flex max-w-60 scroll-mx-8 items-center transition-colors',
                        project.id === current && 'text-fg shadow-[inset_0_-2px_0_var(--c-accent)]'
                    ]}>
                    <a
                        href="/projects/{project.id}"
                        class="flex min-w-0 items-center gap-2 self-stretch pl-3"
                        aria-current={project.id === current ? 'page' : undefined}>
                        <span class="truncate">{project.name}</span>
                        {#if project.unsaved}
                            <span
                                class="bg-accent size-1.5 shrink-0 rounded-full"
                                title="Unsaved changes">
                            </span>
                        {/if}
                    </a>
                    <button
                        type="button"
                        class={[
                            'hover:bg-hover hover:text-fg mx-1 rounded p-0.5',
                            project.id === current
                                ? 'opacity-70'
                                : 'opacity-0 group-hover:opacity-70',
                            'focus-visible:opacity-100'
                        ]}
                        title="Close {project.name}"
                        aria-label="Close {project.name}"
                        onclick={() => close(project)}>
                        <Icon icon={x} class="size-3.5" />
                    </button>
                </div>
            {/each}
        </nav>
        {#if canScrollLeft}
            <div
                class="from-panel text-faint pointer-events-none absolute inset-y-0 left-0 flex w-8 items-start justify-start bg-linear-to-r to-transparent"
                aria-hidden="true">
                <Icon icon={moreLeft} class="size-4" />
            </div>
        {/if}
        {#if canScrollRight}
            <div
                class="from-panel text-faint pointer-events-none absolute inset-y-0 right-0 flex w-8 items-start justify-end bg-linear-to-l to-transparent"
                aria-hidden="true">
                <Icon icon={moreRight} class="size-4" />
            </div>
        {/if}
    </div>
    <a
        href="/"
        class="text-muted hover:bg-hover hover:text-fg -ml-3 flex shrink-0 items-center px-2"
        title="Open or create a project">
        <Icon icon={plus} class="size-4" />
    </a>

    <div class="ml-auto flex items-center gap-2">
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
