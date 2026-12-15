<script lang="ts">
    import Icon from '@iconify/svelte';
    import square from '@iconify-icons/lucide/square';
    import rotate from '@iconify-icons/lucide/rotate-ccw';
    import play from '@iconify-icons/lucide/play';
    import trash from '@iconify-icons/lucide/trash-2';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { JobView, ResultsArrayRef } from '$lib/generated/models';
    import {
        cancelJob,
        deleteJob,
        isActive,
        isOutdated,
        projectJobs,
        rerunJob,
        RunRefused,
        runSetup
    } from '$lib/state/jobs.svelte';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { formatAgo, formatDuration, now } from '$lib/time.svelte';
    import JobState from './JobState.svelte';
    import RunButton from './RunButton.svelte';

    let { store }: { store: ProjectStore } = $props();

    const jobs = $derived(projectJobs(store.id));
    const selectedJob = $derived(
        jobs.find((job) => job.id === page.url.searchParams.get('id')) ?? null
    );
    let error = $state<string | null>(null);

    const solvers = { time_domain: 'Time domain', frequency_domain: 'Frequency domain' };
    const phases = {
        preparing: 'Preparing',
        meshing: 'Meshing',
        solving: 'Solving',
        post_processing: 'Post-processing'
    };

    function open(job: JobView | null) {
        const url = `/projects/${store.id}/jobs${job ? `?id=${job.id}` : ''}`;
        return goto(url, { replaceState: true, keepFocus: true, noScroll: true });
    }

    function duration(job: JobView): string {
        const state = job.state;
        if (state.type === 'running') return formatDuration(now() - Date.parse(state.started_at));
        if (state.type === 'finished' || state.type === 'failed') {
            const started = 'started_at' in state ? Date.parse(state.started_at) : NaN;
            return Number.isNaN(started)
                ? '—'
                : formatDuration(Date.parse(state.finished_at) - started);
        }
        return '—';
    }

    async function act(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            if (failure instanceof RunRefused) {
                error = [failure.message, ...failure.issues.map((issue) => issue.message)].join(
                    ' · '
                );
            } else {
                error = errorMessage(failure);
            }
        }
    }

    const rerun = (job: JobView) =>
        act(async () => {
            const next = await rerunJob(job.id);
            await open(next);
        });

    const runCurrent = (job: JobView) =>
        act(async () => {
            const next = await runSetup(store.id, job.setup);
            await open(next);
        });

    async function remove(job: JobView) {
        const answer = await ask(
            'Delete job?',
            `The ${job.setup_name} run of ${new Date(job.submitted_at).toLocaleString()} and its results will be deleted. This cannot be undone.`,
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer !== 'delete') return;
        await act(async () => {
            await deleteJob(job.id);
            if (selectedJob?.id === job.id) await open(null);
        });
    }

    // The results index of the selected finished job.
    let results = $state<ResultsArrayRef | null>(null);
    $effect(() => {
        const job = selectedJob;
        results = null;
        if (!job || job.state.type !== 'finished') return;
        let current = true;
        api.results(job.id)
            .then((response) => {
                if (current) results = ok(response).data;
            })
            .catch(() => {});
        return () => {
            current = false;
        };
    });

    const excitationName = (id: number | null | undefined) =>
        id == null
            ? null
            : (store.details?.excitations.find((e) => e.id === id)?.name ?? `excitation ${id}`);

    const dataNames = {
        time_signal: 'time signal and spectrum',
        spectrum: 'spectrum',
        field_snapshot: 'field at a frequency',
        field_series: 'field over time',
        s_matrix: 'S-matrix'
    };

    const iconButton = 'rounded p-1.5 text-muted hover:bg-hover hover:text-fg disabled:opacity-30';
</script>

<div class="grid gap-4 p-5">
    <div class="flex items-center gap-3">
        <h2 class="text-base font-semibold">Jobs</h2>
        <span class="text-muted text-xs">
            {jobs.length}
            {jobs.length === 1 ? 'job' : 'jobs'}{jobs.filter(isActive).length
                ? ` · ${jobs.filter(isActive).length} active`
                : ''}
        </span>
        <span class="ml-auto"><RunButton {store} primary /></span>
    </div>
    <p class="text-muted max-w-3xl">
        A job runs a setup on a snapshot of the project taken when it was queued. A job is
        <em>outdated</em>
        once the project has changed since:
        <em>Rerun</em>
        repeats the same snapshot,
        <em>Run again</em>
        runs the project as it is now.
    </p>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}

    {#if jobs.length === 0}
        <p class="text-muted">No jobs yet. Run a setup to start one.</p>
    {:else}
        <table class="w-full border-collapse text-left">
            <thead>
                <tr class="border-line text-muted border-b text-xs">
                    <th class="px-2 py-1.5 font-medium">Setup</th>
                    <th class="px-2 py-1.5 font-medium">State</th>
                    <th class="px-2 py-1.5 font-medium">Queued</th>
                    <th class="px-2 py-1.5 font-medium">Took</th>
                    <th class="px-2 py-1.5"></th>
                </tr>
            </thead>
            <tbody>
                {#each jobs as job (job.id)}
                    {@const outdated = isOutdated(job)}
                    <tr
                        class={[
                            'border-line cursor-pointer border-b',
                            job.id === selectedJob?.id ? 'bg-accent-soft' : 'hover:bg-hover'
                        ]}
                        onclick={() => open(job)}>
                        <td class="px-2 py-1.5">
                            <div class="flex items-center gap-2">
                                <span>{job.setup_name}</span>
                                {#if outdated}
                                    <span
                                        class="border-warn/50 text-warn rounded border px-1 text-[10px] tracking-wide uppercase"
                                        title="The project changed since this job was queued">
                                        outdated
                                    </span>
                                {/if}
                            </div>
                            <div class="text-faint text-xs">{solvers[job.solver]}</div>
                        </td>
                        <td class="px-2 py-1.5"><JobState state={job.state} /></td>
                        <td class="text-muted px-2 py-1.5 text-xs whitespace-nowrap">
                            {formatAgo(job.submitted_at, now())}
                        </td>
                        <td class="text-muted px-2 py-1.5 text-xs tabular-nums">{duration(job)}</td>
                        <td class="px-2 py-1.5 text-right whitespace-nowrap">
                            <!-- Buttons act without selecting the row. -->
                            {#if isActive(job)}
                                <button
                                    type="button"
                                    class={iconButton}
                                    title="Cancel"
                                    aria-label="Cancel"
                                    onclick={(event) => {
                                        event.stopPropagation();
                                        act(() => cancelJob(job.id));
                                    }}>
                                    <Icon icon={square} class="size-4" />
                                </button>
                            {:else}
                                <button
                                    type="button"
                                    class={iconButton}
                                    title="Rerun the same snapshot"
                                    aria-label="Rerun"
                                    onclick={(event) => {
                                        event.stopPropagation();
                                        rerun(job);
                                    }}>
                                    <Icon icon={rotate} class="size-4" />
                                </button>
                                <button
                                    type="button"
                                    class="{iconButton} hover:bg-danger-soft hover:text-danger"
                                    title="Delete"
                                    aria-label="Delete"
                                    onclick={(event) => {
                                        event.stopPropagation();
                                        remove(job);
                                    }}>
                                    <Icon icon={trash} class="size-4" />
                                </button>
                            {/if}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
    {/if}

    {#if selectedJob}
        {@const job = selectedJob}
        {@const state = job.state}
        {@const outdated = isOutdated(job)}
        {@const setupExists = store.details?.setups.some((s) => s.id === job.setup) ?? false}
        <section class="border-line grid max-w-3xl gap-3 rounded border p-4">
            <div class="flex items-center gap-3">
                <h3 class="font-semibold">{job.setup_name}</h3>
                <JobState {state} />
                <span class="text-faint ml-auto font-mono text-xs">{job.id}</span>
            </div>
            {#if state.type === 'running'}
                <p>
                    {phases[state.progress.phase]}{state.progress.excitation != null
                        ? ` · ${excitationName(state.progress.excitation)}`
                        : ''}{state.progress.fraction != null
                        ? ` · ${Math.round(state.progress.fraction * 100)} %`
                        : ''}
                    {#if state.progress.message}<span class="text-muted">
                            · {state.progress.message}
                        </span>{/if}
                </p>
            {:else if state.type === 'failed'}
                <p class="text-danger whitespace-pre-line">{state.error}</p>
            {/if}
            <dl class="grid grid-cols-[8rem_1fr] gap-y-1 text-xs">
                <dt class="text-muted">Queued</dt>
                <dd>{new Date(job.submitted_at).toLocaleString()}</dd>
                {#if 'started_at' in state}
                    <dt class="text-muted">Started</dt>
                    <dd>{new Date(state.started_at).toLocaleString()}</dd>
                {/if}
                {#if 'finished_at' in state}
                    <dt class="text-muted">Ended</dt>
                    <dd>
                        {new Date(state.finished_at).toLocaleString()}{duration(job) !== '—'
                            ? ` (${duration(job)})`
                            : ''}
                    </dd>
                {/if}
                <dt class="text-muted">Snapshot</dt>
                <dd>
                    {#if outdated}
                        <span class="text-warn">outdated: the project changed since</span>
                    {:else if outdated === false}
                        matches the project
                    {:else}
                        the project is not open
                    {/if}
                </dd>
            </dl>
            {#if !isActive(job)}
                <div class="flex gap-2">
                    <button
                        type="button"
                        class="border-line hover:bg-hover inline-flex items-center gap-1.5 rounded border px-2.5 py-1"
                        onclick={() => rerun(job)}>
                        <Icon icon={rotate} class="size-3.5" /> Rerun
                    </button>
                    {#if outdated && setupExists}
                        <button
                            type="button"
                            class="bg-accent text-on-accent inline-flex items-center gap-1.5 rounded px-2.5 py-1 hover:opacity-90"
                            onclick={() => runCurrent(job)}>
                            <Icon icon={play} class="size-3.5" /> Run again with the current project
                        </button>
                    {/if}
                </div>
            {/if}
            {#if results}
                <div class="grid gap-1">
                    <h4 class="text-muted text-xs font-medium tracking-wide uppercase">Results</h4>
                    <ul class="text-xs">
                        {#each results.outputs as result, index (index)}
                            <li>
                                <span class="font-medium">{result.name}</span>
                                {#if result.excitation != null}<span class="text-muted">
                                        · {excitationName(result.excitation)}
                                    </span>{/if}
                                <span class="text-faint">· {dataNames[result.data.type]}</span>
                            </li>
                        {/each}
                    </ul>
                    <a
                        class="text-accent text-xs hover:underline"
                        href="/projects/{store.id}/results?job={job.id}">
                        Show the results
                    </a>
                </div>
            {/if}
        </section>
    {/if}
</div>
