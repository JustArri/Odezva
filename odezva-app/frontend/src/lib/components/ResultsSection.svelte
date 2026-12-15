<script lang="ts">
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { JobView, ResultsArrayRef } from '$lib/generated/models';
    import { isOutdated, projectJobs } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { formatAgo, now } from '$lib/time.svelte';
    import ResultView from './ResultView.svelte';
    import RunButton from './RunButton.svelte';

    let { store }: { store: ProjectStore } = $props();

    const finished = $derived(projectJobs(store.id).filter((job) => job.state.type === 'finished'));
    // `?job=` picks the job, newest finished by default; `?id=` the result.
    const job = $derived(
        finished.find((candidate) => candidate.id === page.url.searchParams.get('job')) ??
            finished[0] ??
            null
    );
    const resultIndex = $derived(Number(page.url.searchParams.get('id') ?? 0) || 0);

    function show(next: JobView | null, index = 0) {
        const params = new URLSearchParams();
        if (next) params.set('job', next.id);
        if (index) params.set('id', String(index));
        const query = params.size ? `?${params}` : '';
        return goto(`/projects/${store.id}/results${query}`, {
            replaceState: true,
            keepFocus: true,
            noScroll: true
        });
    }

    // Results indexes never change, so each is fetched once.
    const indexes = new Map<string, Promise<ResultsArrayRef>>();
    let results = $state.raw<ResultsArrayRef | null>(null);
    let error = $state<string | null>(null);
    $effect(() => {
        const id = job?.id;
        results = null;
        error = null;
        if (!id) return;
        let current = true;
        let entry = indexes.get(id);
        if (!entry) {
            entry = api.results(id).then((response) => ok(response).data);
            indexes.set(id, entry);
            entry.catch(() => indexes.delete(id));
        }
        entry
            .then((index) => {
                if (current) results = index;
            })
            .catch((failure) => {
                if (current) error = errorMessage(failure);
            });
        return () => {
            current = false;
        };
    });

    const result = $derived(results?.outputs[resultIndex] ?? results?.outputs[0] ?? null);
    const excitationName = (id: number) =>
        store.details?.excitations.find((e) => e.id === id)?.name ?? `excitation ${id}`;
    const kinds = {
        time_signal: 'time signal',
        spectrum: 'spectrum',
        field_snapshot: 'field at a frequency',
        field_series: 'field over time',
        s_matrix: 'S-matrix'
    };
</script>

<div class="flex h-full min-h-0 flex-col">
    <div class="border-line flex flex-wrap items-center gap-3 border-b px-5 py-3">
        <h2 class="text-base font-semibold">Results</h2>
        {#if finished.length}
            <label class="flex items-center gap-2 text-xs">
                <span class="text-muted">of</span>
                <select
                    class="border-line bg-raised focus:border-accent rounded border px-1.5 py-1 outline-none"
                    value={job?.id}
                    onchange={(event) =>
                        show(finished.find((j) => j.id === event.currentTarget.value) ?? null)}>
                    {#each finished as option (option.id)}
                        <option value={option.id}>
                            {option.setup_name} · {formatAgo(option.submitted_at, now())}
                        </option>
                    {/each}
                </select>
            </label>
            {#if job && isOutdated(job)}
                <span
                    class="border-warn/50 text-warn rounded border px-1 text-[10px] tracking-wide uppercase"
                    title="The project changed since this job was queued; the geometry drawn behind fields is the current one">
                    outdated
                </span>
            {/if}
            {#if job}
                <a
                    class="text-accent text-xs hover:underline"
                    href="/projects/{store.id}/jobs?id={job.id}">
                    Job details
                </a>
            {/if}
        {/if}
        <span class="ml-auto"><RunButton {store} /></span>
    </div>

    {#if !finished.length}
        <p class="text-muted p-5">No results yet: they appear here when a job finishes.</p>
    {:else if error}
        <p class="text-danger p-5">{error}</p>
    {:else if !results}
        <p class="text-muted p-5">Loading…</p>
    {:else if !results.outputs.length}
        <p class="text-muted p-5">This job produced no results.</p>
    {:else}
        <div class="flex min-h-0 flex-1">
            <ul class="border-line w-56 shrink-0 overflow-auto border-r py-2" aria-label="Results">
                {#each results.outputs as entry, index (index)}
                    <li>
                        <button
                            type="button"
                            class={[
                                'w-full px-4 py-1.5 text-left',
                                entry === result ? 'bg-accent-soft text-accent' : 'hover:bg-hover'
                            ]}
                            aria-current={entry === result}
                            onclick={() => show(job, index)}>
                            <div class="truncate">{entry.name}</div>
                            <div class="text-faint truncate text-xs">
                                {entry.excitation != null
                                    ? `${excitationName(entry.excitation)} · `
                                    : ''}{kinds[entry.data.type]}
                            </div>
                        </button>
                    </li>
                {/each}
            </ul>
            <div class="min-w-0 flex-1 overflow-auto p-5">
                {#if job && result}
                    {#key `${job.id}/${results.outputs.indexOf(result)}`}
                        <ResultView {store} {job} {result} />
                    {/key}
                {/if}
            </div>
        </div>
    {/if}
</div>
