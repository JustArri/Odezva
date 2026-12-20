<script lang="ts">
    import Icon from '@iconify/svelte';
    import chevron from '@iconify-icons/lucide/chevron-right';
    import type { Job } from '$lib/generated/runtime/models';
    import { expandedJobs } from '$lib/state/jobs.svelte';

    /** Shows or hides a group job's parts in the job lists. */
    let { job }: { job: Job } = $props();

    const open = $derived(expandedJobs.has(job.id));
    const count = $derived(job.parts?.length ?? 0);
</script>

<button
    type="button"
    class="text-muted hover:text-fg shrink-0 rounded p-0.5"
    aria-expanded={open}
    aria-label="{open ? 'Hide' : 'Show'} its {count} jobs"
    title="{open ? 'Hide' : 'Show'} its {count} jobs"
    onclick={(event) => {
        event.stopPropagation();
        if (open) expandedJobs.delete(job.id);
        else expandedJobs.add(job.id);
    }}>
    <Icon icon={chevron} class={['size-3.5 transition-transform', open && 'rotate-90']} />
</button>
