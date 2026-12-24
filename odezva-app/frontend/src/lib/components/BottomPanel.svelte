<script lang="ts">
    import { formatDateTime } from '$lib/time.svelte';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import Icon from '@iconify/svelte';
    import alert from '@iconify-icons/lucide/circle-alert';
    import warning from '@iconify-icons/lucide/triangle-alert';
    import {
        allJobs,
        isOutdated,
        nestParts,
        partLabels,
        shortId,
        shownJobs
    } from '$lib/state/jobs.svelte';
    import ExpandJob from './ExpandJob.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import chevronDown from '@iconify-icons/lucide/chevron-down';
    import chevronUp from '@iconify-icons/lucide/chevron-up';
    import chevron from '@iconify-icons/lucide/chevron-right';
    import goIcon from '@iconify-icons/lucide/arrow-up-right';
    import copyIcon from '@iconify-icons/lucide/copy';
    import checkIcon from '@iconify-icons/lucide/check';
    import { SvelteSet } from 'svelte/reactivity';
    import type { Issue, ProjectStore } from '$lib/state/project.svelte';
    import { describeTarget, issueHref } from '$lib/issues';
    import JobState from './JobState.svelte';
    import ParametersEditor from './ParametersEditor.svelte';
    import MasksEditor from './MasksEditor.svelte';
    import TablesEditor from './TablesEditor.svelte';
    import {
        fitIssues,
        jobIssues,
        loadFitWarnings,
        loadJobWarnings,
        settingIssues,
        warnedJobs,
        type AppWarning
    } from '$lib/state/warnings.svelte';

    let { store }: { store: ProjectStore } = $props();

    const projectId = $derived(store.id);

    /** The issue rows shown whole. */
    const expanded = new SvelteSet<string>();

    /** Where an issue is, short for its line: a job list's setups left out. */
    const shortWhere = (where: string) => where.replace(/\s*\(.*\)$/, '');
    const jobs = $derived(allJobs().filter((job) => job.project === projectId));
    const shown = $derived(
        shownJobs(
            nestParts(jobs),
            page.url.pathname.endsWith('/jobs') ? page.url.searchParams.get('id') : null
        )
    );
    const parts = $derived(partLabels(jobs));
    const issues = $derived(store.issues);

    /** The row whose text was just copied, for a moment. */
    let copied = $state<string | null>(null);
    async function copyIssue(key: string, where: string, message: string) {
        await navigator.clipboard.writeText(`${message}\n${where}`);
        copied = key;
        setTimeout(() => copied === key && (copied = null), 1500);
    }
    const errors = $derived(issues.filter((issue) => !issue.warning).length);
    // The job opened in Results or Jobs, whose warnings show even when older.
    const opened = $derived(
        page.url.pathname.endsWith('/results')
            ? page.url.searchParams.get('job')
            : page.url.pathname.endsWith('/jobs')
              ? page.url.searchParams.get('id')
              : null
    );
    const warned = $derived(warnedJobs(jobs, opened));
    $effect(() => loadJobWarnings(warned, jobs));
    $effect(() => loadFitWarnings(projectId, store.details));
    const warnings: AppWarning[] = $derived([
        ...settingIssues(projectId, store.details),
        ...fitIssues(projectId, store.details),
        ...jobIssues(projectId, warned, jobs)
    ]);
    /** Whether an issue needs no setup prefix: a model issue, or about its setup. */
    const ownSetup = (issue: Issue) =>
        issue.setup == null || (issue.target.kind === 'setup' && issue.target.id === issue.setup);
    function issueLink(issue: Issue): string {
        return `/projects/${projectId}/${issueHref(issue.target)}`;
    }
    const setupName = (id: number) =>
        store.details?.setups.find((setup) => setup.id === id)?.name ?? `setup ${id}`;
    const badParameters = $derived(
        (store.details?.parameters ?? []).filter((parameter) => parameter.value.kind === 'error')
            .length
    );
    const badTables = $derived(
        (store.details?.tables ?? []).filter((table) =>
            table.rows.some((row) => row.some((cell) => cell.value.kind === 'error'))
        ).length
    );
    const active = $derived(
        jobs.filter((job) => job.state.type === 'queued' || job.state.type === 'running').length
    );

    const tabs = $derived([
        {
            id: 'issues' as const,
            label: 'Issues',
            count: errors || issues.length + warnings.length,
            tone: errors ? 'danger' : 'warn'
        },
        { id: 'jobs' as const, label: 'Jobs', count: active, tone: 'accent' },
        { id: 'parameters' as const, label: 'Parameters', count: badParameters, tone: 'danger' },
        { id: 'masks' as const, label: 'Masks', count: 0, tone: 'accent' },
        { id: 'tables' as const, label: 'Tables', count: badTables, tone: 'danger' }
    ]);

    // Resizing by dragging the top edge, at most 70 % of the window.
    function startResize(event: PointerEvent) {
        event.preventDefault();
        const startY = event.clientY;
        const startHeight = ui.bottomHeight;
        const move = (moved: PointerEvent) => {
            const limit = window.innerHeight * 0.7;
            ui.bottomHeight = Math.min(limit, startHeight + startY - moved.clientY);
        };
        const up = () => {
            window.removeEventListener('pointermove', move);
            window.removeEventListener('pointerup', up);
            document.body.style.cursor = '';
        };
        document.body.style.cursor = 'row-resize';
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', up);
    }
</script>

<!-- One line an issue: what, then where, short; a click shows it all. -->
{#snippet row(key: string, href: string, isWarning: boolean, where: string, message: string)}
    {@const open = expanded.has(key)}
    <li class="text-xs">
        <div class="hover:bg-hover group flex items-center gap-1.5 rounded px-1">
            <button
                type="button"
                class="flex min-w-0 flex-1 items-center gap-1.5 py-1 text-left"
                aria-expanded={open}
                onclick={() => (open ? expanded.delete(key) : expanded.add(key))}>
                <Icon
                    icon={chevron}
                    class={[
                        'text-muted size-3 shrink-0 transition-transform',
                        open && 'rotate-90'
                    ]} />
                <Icon
                    icon={isWarning ? warning : alert}
                    class={['size-3.5 shrink-0', isWarning ? 'text-warn' : 'text-danger']} />
                <span class={['text-fg/85 min-w-0 flex-1', !open && 'truncate']}>{message}</span>
                {#if !open}
                    <span class="text-muted max-w-[35%] shrink-0 truncate">
                        {shortWhere(where)}
                    </span>
                {/if}
            </button>
            <button
                type="button"
                class="text-muted hover:text-fg shrink-0 rounded p-0.5"
                aria-label="Copy its text"
                title="Copy its text"
                onclick={() => copyIssue(key, where, message)}>
                <Icon icon={copied === key ? checkIcon : copyIcon} class="size-3.5" />
            </button>
            <a
                {href}
                class="text-muted hover:text-fg shrink-0 rounded p-0.5"
                aria-label="Go to it"
                title="Go to it">
                <Icon icon={goIcon} class="size-3.5" />
            </a>
        </div>
        {#if open}
            <p class="text-muted pb-1.5 pl-[2.6rem]">{where}</p>
        {/if}
    </li>
{/snippet}

<section
    class="border-line bg-panel relative flex shrink-0 flex-col border-t"
    style:height={ui.bottomOpen ? `${ui.bottomHeight}px` : undefined}>
    {#if ui.bottomOpen}
        <!-- Drag the top edge to resize; the height is remembered. -->
        <button
            type="button"
            class="hover:bg-accent/40 absolute inset-x-0 -top-1 z-10 h-2 cursor-row-resize"
            aria-label="Resize the panel (arrow keys)"
            onpointerdown={startResize}
            onkeydown={(event) => {
                if (event.key === 'ArrowUp') ui.bottomHeight += 24;
                if (event.key === 'ArrowDown') ui.bottomHeight -= 24;
            }}>
        </button>
    {/if}
    <div class="flex h-8 shrink-0 items-stretch text-xs" role="tablist">
        {#each tabs as tab (tab.id)}
            {@const selected = ui.bottomOpen && ui.bottomTab === tab.id}
            <button
                type="button"
                role="tab"
                aria-selected={selected}
                class={[
                    'flex items-center gap-1.5 px-3',
                    selected
                        ? 'text-fg shadow-[inset_0_-2px_0_var(--c-accent)]'
                        : 'text-muted hover:text-fg'
                ]}
                title={selected ? 'Hide the panel' : undefined}
                onclick={() => {
                    if (selected) ui.bottomOpen = false;
                    else ui.bottomTab = tab.id;
                }}>
                {tab.label}
                {#if tab.count}
                    <span
                        class={[
                            'rounded-full px-1.5 text-[10px] leading-4 font-medium tabular-nums',
                            tab.tone === 'danger'
                                ? 'bg-danger-soft text-danger'
                                : tab.tone === 'warn'
                                  ? 'bg-warn-soft text-warn'
                                  : 'bg-accent-soft text-accent'
                        ]}>
                        {tab.count}
                    </span>
                {/if}
            </button>
        {/each}
        <button
            type="button"
            class="text-muted hover:text-fg ml-auto px-3"
            aria-label={ui.bottomOpen ? 'Hide the panel' : 'Show the panel'}
            title={ui.bottomOpen ? 'Hide the panel' : 'Show the panel'}
            onclick={() => (ui.bottomOpen = !ui.bottomOpen)}>
            <Icon icon={ui.bottomOpen ? chevronDown : chevronUp} class="size-4" />
        </button>
    </div>

    {#if ui.bottomOpen}
        <div
            class={[
                'border-line min-h-0 flex-1 overflow-auto border-t py-2',
                ui.bottomTab === 'jobs' ? 'px-1' : 'px-3'
            ]}>
            {#if ui.bottomTab === 'issues'}
                {#if store.model == null && !warnings.length}
                    <p class="text-muted">Check the project to see its issues.</p>
                {:else if issues.length === 0 && !warnings.length}
                    <p class="text-muted">
                        No issues{store.dirty
                            ? ' in the last model; it misses the latest edits'
                            : ''}.
                    </p>
                {:else}
                    {#if store.dirty && issues.length}
                        <p class="text-warn mb-1 text-xs">
                            The model's issues are the last model's; it misses the latest edits.
                        </p>
                    {/if}
                    <ul>
                        {#each issues as issue, index (index)}
                            {@render row(
                                `issue-${index}`,
                                issueLink(issue),
                                issue.warning ?? false,
                                `${ownSetup(issue) ? '' : `${setupName(issue.setup!)}: `}${describeTarget(
                                    issue.target,
                                    store.details
                                )}${issue.field ? ` · ${issue.field}` : ''}`,
                                issue.message
                            )}
                        {/each}
                        {#each warnings as entry, index (index)}
                            {@render row(
                                `warning-${index}`,
                                entry.href,
                                true,
                                entry.where,
                                entry.message
                            )}
                        {/each}
                    </ul>
                {/if}
            {:else if ui.bottomTab === 'parameters'}
                <ParametersEditor {store} />
            {:else if ui.bottomTab === 'masks'}
                <MasksEditor {store} />
            {:else if ui.bottomTab === 'tables'}
                <TablesEditor {store} />
            {:else if jobs.length === 0}
                <!-- The jobs tab pads by 1 for its table; its message takes the rest. -->
                <p class="text-muted px-2">No jobs for this project yet.</p>
            {:else}
                <!-- Fixed widths, so a job starting or finishing moves no column. -->
                <table class="w-full table-fixed text-left">
                    <colgroup>
                        <col />
                        <col class="w-[22rem]" />
                        <col class="w-40" />
                    </colgroup>
                    <tbody>
                        {#each shown as job (job.id)}
                            {@const href = `/projects/${projectId}/jobs?id=${job.id}`}
                            <!-- The whole row opens the job; the link serves the keyboard. -->
                            <tr
                                class={[
                                    'border-line cursor-pointer border-b last:border-0',
                                    page.url.searchParams.get('id') === job.id &&
                                    page.url.pathname.endsWith('/jobs')
                                        ? 'selected-row'
                                        : 'hover:bg-row'
                                ]}
                                onclick={(event) => {
                                    if (!(event.target as Element).closest('a')) {
                                        void goto(href, { noScroll: true });
                                    }
                                }}>
                                <td class={['truncate py-1 pr-4', job.part_of ? 'pl-8' : 'pl-2']}>
                                    {#if job.parts?.length}
                                        <span class="inline-block align-middle">
                                            <ExpandJob {job} />
                                        </span>
                                    {/if}
                                    <a {href} class="hover:underline">
                                        {job.part_of
                                            ? (parts.get(job.id) ?? 'Part')
                                            : job.setup_name}
                                    </a>
                                    <span class="text-faint ml-1 font-mono text-xs" title={job.id}>
                                        {shortId(job.id)}
                                    </span>
                                    {#if job.combination}
                                        <span class="text-muted ml-1 text-xs">
                                            combined from {shortId(job.combination.source)}
                                        </span>
                                    {/if}
                                    {#if isOutdated(job)}
                                        <span
                                            class="text-warn ml-1 text-[10px] tracking-wide uppercase"
                                            title="The project changed since this job was queued">
                                            outdated
                                        </span>
                                    {/if}
                                </td>
                                <td class="overflow-hidden py-1 pr-4">
                                    <JobState state={job.state} queue={job.queue} />
                                </td>
                                <td
                                    class="text-faint py-1 pr-2 text-right font-mono text-xs whitespace-nowrap">
                                    {formatDateTime(job.submitted_at)}
                                </td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </div>
    {/if}
</section>
