<script lang="ts">
    import { allJobs } from '$lib/state/jobs.svelte';
    import JobState from './JobState.svelte';

    let { projectId }: { projectId: string } = $props();

    let tab = $state<'issues' | 'jobs'>('jobs');
    const jobs = $derived(allJobs().filter((job) => job.project === projectId));
    const active = $derived(
        jobs.filter((job) => job.state.type === 'queued' || job.state.type === 'running').length
    );
</script>

<section class="border-line bg-panel flex h-44 shrink-0 flex-col border-t">
    <div class="border-line flex h-8 shrink-0 items-stretch border-b text-xs" role="tablist">
        {#each [['issues', 'Issues'], ['jobs', `Jobs${active ? ` (${active} active)` : ''}`]] as [id, label] (id)}
            <button
                type="button"
                role="tab"
                aria-selected={tab === id}
                class={[
                    'px-3',
                    tab === id
                        ? 'text-fg shadow-[inset_0_-2px_0_var(--c-accent)]'
                        : 'text-muted hover:text-fg'
                ]}
                onclick={() => (tab = id as typeof tab)}>
                {label}
            </button>
        {/each}
    </div>

    <div class="min-h-0 flex-1 overflow-auto px-3 py-2">
        {#if tab === 'issues'}
            <p class="text-muted">Model issues will show here.</p>
        {:else if jobs.length === 0}
            <p class="text-muted">No jobs for this project yet.</p>
        {:else}
            <table class="w-full text-left">
                <tbody>
                    {#each jobs as job (job.id)}
                        <tr class="border-line border-b last:border-0">
                            <td class="py-1 pr-4 whitespace-nowrap">{job.setup_name}</td>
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
