<script lang="ts">
    import Icon from '@iconify/svelte';
    import alert from '@iconify-icons/lucide/circle-alert';
    import { allJobs, isOutdated } from '$lib/state/jobs.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import type { Issue, ProjectStore } from '$lib/state/project.svelte';
    import { describeTarget, sectionOf } from '$lib/issues';
    import JobState from './JobState.svelte';

    let { store }: { store: ProjectStore } = $props();

    const projectId = $derived(store.id);
    const jobs = $derived(allJobs().filter((job) => job.project === projectId));
    const issues = $derived(store.issues);
    /** Whether an issue needs no setup prefix: a model issue, or about its setup. */
    const ownSetup = (issue: Issue) =>
        issue.setup == null || (issue.target.kind === 'setup' && issue.target.id === issue.setup);
    function issueLink(issue: Issue): string {
        const target = issue.target;
        const id = 'id' in target ? `?id=${target.id}` : '';
        return `/projects/${projectId}/${sectionOf(target)}${id}`;
    }
    const setupName = (id: number) =>
        store.details?.setups.find((setup) => setup.id === id)?.name ?? `setup ${id}`;
    const active = $derived(
        jobs.filter((job) => job.state.type === 'queued' || job.state.type === 'running').length
    );
</script>

<section class="border-line bg-panel flex h-44 shrink-0 flex-col border-t">
    <div class="border-line flex h-8 shrink-0 items-stretch border-b text-xs" role="tablist">
        {#each [['issues', `Issues${issues.length ? ` (${issues.length})` : ''}`], ['jobs', `Jobs${active ? ` (${active} active)` : ''}`]] as [id, label] (id)}
            <button
                type="button"
                role="tab"
                aria-selected={ui.bottomTab === id}
                class={[
                    'px-3',
                    ui.bottomTab === id
                        ? 'text-fg shadow-[inset_0_-2px_0_var(--c-accent)]'
                        : 'text-muted hover:text-fg'
                ]}
                onclick={() => (ui.bottomTab = id as typeof ui.bottomTab)}>
                {label}
            </button>
        {/each}
    </div>

    <div class="min-h-0 flex-1 overflow-auto px-3 py-2">
        {#if ui.bottomTab === 'issues'}
            {#if store.model == null}
                <p class="text-muted">Update the model to check the project.</p>
            {:else if issues.length === 0}
                <p class="text-muted">
                    No issues{store.dirty ? ' in the last model; it misses the latest edits' : ''}.
                </p>
            {:else}
                {#if store.dirty}
                    <p class="text-warn mb-1 text-xs">
                        These are the last model's issues; it misses the latest edits.
                    </p>
                {/if}
                <ul>
                    {#each issues as issue, index (index)}
                        <li>
                            <a
                                href={issueLink(issue)}
                                class="hover:bg-hover flex items-baseline gap-2 rounded px-1 py-0.5">
                                <Icon
                                    icon={alert}
                                    class="text-danger size-3.5 shrink-0 self-center" />
                                <span class="text-muted shrink-0 text-xs">
                                    {ownSetup(issue)
                                        ? ''
                                        : `${setupName(issue.setup!)}: `}{describeTarget(
                                        issue.target,
                                        store.details
                                    )}{issue.field ? ` · ${issue.field}` : ''}
                                </span>
                                <span>{issue.message}</span>
                            </a>
                        </li>
                    {/each}
                </ul>
            {/if}
        {:else if jobs.length === 0}
            <p class="text-muted">No jobs for this project yet.</p>
        {:else}
            <table class="w-full text-left">
                <tbody>
                    {#each jobs as job (job.id)}
                        <tr class="border-line border-b last:border-0">
                            <td class="py-1 pr-4 whitespace-nowrap">
                                <a
                                    href="/projects/{projectId}/jobs?id={job.id}"
                                    class="hover:underline">
                                    {job.setup_name}
                                </a>
                                {#if isOutdated(job)}
                                    <span
                                        class="text-warn ml-1 text-[10px] tracking-wide uppercase"
                                        title="The project changed since this job was queued">
                                        outdated
                                    </span>
                                {/if}
                            </td>
                            <td class="py-1 pr-4"><JobState state={job.state} /></td>
                            <td class="text-faint py-1 text-right text-xs whitespace-nowrap">
                                {new Date(job.submitted_at).toLocaleString()}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
    </div>
</section>
