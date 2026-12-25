<script lang="ts">
    import { pointLabel } from '$lib/units';
    import { terminalLabel } from '$lib/excitations';
    import DragNumber from './DragNumber.svelte';
    import Icon from '@iconify/svelte';
    import square from '@iconify-icons/lucide/square';
    import rotate from '@iconify-icons/lucide/rotate-ccw';
    import play from '@iconify-icons/lucide/play';
    import trash from '@iconify-icons/lucide/trash-2';
    import merge from '@iconify-icons/lucide/merge';
    import { timeUnits } from '$lib/units';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import * as api from '$lib/generated/runtime/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { Job, ResultsArrayRef, Terminal } from '$lib/generated/runtime/models';
    import {
        cancelJob,
        queueText,
        setJobPriority,
        combineJob,
        deleteJob,
        isActive,
        isOutdated,
        phaseLabels,
        projectJobs,
        nestParts,
        partLabels,
        shownJobs,
        rerunJob,
        runOptimization,
        runMeshPasses,
        adaptationRecord,
        RunRefused,
        runSetup,
        shortId,
        jobServiceName
    } from '$lib/state/jobs.svelte';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { formatAgo, formatDateTime, formatDuration, now } from '$lib/time.svelte';
    import { solverName } from '$lib/state/solvers.svelte';
    import { jobServices } from '$lib/state/jobServices.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import PaneResizer from './PaneResizer.svelte';
    import JobState from './JobState.svelte';
    import AdaptationView from './AdaptationView.svelte';
    import StudyView from './StudyView.svelte';
    import ExpandJob from './ExpandJob.svelte';
    import Help from './Help.svelte';
    import { SvelteSet } from 'svelte/reactivity';

    let { store }: { store: ProjectStore } = $props();

    const jobs = $derived(nestParts(projectJobs(store.id)));
    const parts = $derived(partLabels(projectJobs(store.id)));
    const selectedJob = $derived(
        jobs.find((job) => job.id === page.url.searchParams.get('id')) ?? null
    );
    let error = $state<string | null>(null);

    function open(job: Job | null) {
        const url = `/projects/${store.id}/jobs${job ? `?id=${job.id}` : ''}`;
        return goto(url, { replaceState: true, keepFocus: true, noScroll: true });
    }

    function duration(job: Job): string {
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

    const rerun = (job: Job) =>
        act(async () => {
            const next = await rerunJob(job.id);
            await open(next);
        });

    /** Runs what `job` ran from the project as it is now. */
    const runCurrent = (job: Job) =>
        act(async () => {
            const next =
                job.study && job.optimization != null
                    ? await runOptimization(store.id, job.optimization)
                    : job.adapt
                      ? await runMeshPasses(
                            store.id,
                            job.setup,
                            (await adaptationRecord(job.id)).settings
                        )
                      : await runSetup(store.id, job.setup);
            await open(next);
        });

    async function remove(job: Job) {
        const answer = await ask(
            'Delete job?',
            `Job ${shortId(job.id)} (${job.setup_name}, queued ${formatDateTime(job.submitted_at)}) and its results will be deleted. This cannot be undone.`,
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

    // The terminals the selected job solved one at a time, which a
    // combination can drive.
    const solved = $derived.by(() => {
        const seen = new Map<string, Terminal>();
        for (const result of results?.outputs ?? []) {
            const terminal = result.terminal;
            if (terminal) seen.set(`${terminal.excitation}:${terminal.mode}`, terminal);
        }
        return [...seen.values()];
    });
    const combinable = $derived(
        selectedJob?.state.type === 'finished' && !selectedJob.combination && solved.length > 0
    );

    type DriveDraft = { terminal: Terminal; on: boolean; amplitude: string; delay: string };
    let combining = $state(false);
    let drafts = $state<DriveDraft[]>([]);
    let referenceSignal = $state<number | null>(null);
    $effect(() => {
        // A fresh form for each job.
        void selectedJob?.id;
        combining = false;
    });

    function startCombining() {
        drafts = solved.map((terminal) => ({ terminal, on: true, amplitude: '1', delay: '0' }));
        referenceSignal = null;
        combining = true;
    }

    const combine = (job: Job) =>
        act(async () => {
            const next = await combineJob(job.id, {
                drives: drafts
                    .filter((draft) => draft.on)
                    .map((draft) => ({
                        excitation: draft.terminal.excitation,
                        mode: draft.terminal.mode,
                        amplitude: draft.amplitude.trim() || undefined,
                        delay: draft.delay.trim() || undefined
                    })),
                reference_signal: referenceSignal
            });
            combining = false;
            await open(next);
        });

    const sourceOf = (job: Job) =>
        job.combination ? jobs.find((other) => other.id === job.combination?.source) : undefined;

    /**
     * Each output and terminal once: a sweep's or a study's results hold
     * one per point.
     */
    function perOutput(outputs: ResultsArrayRef['outputs']) {
        const seen = new Map<string, { result: (typeof outputs)[number]; points: number }>();
        for (const result of outputs) {
            const key = JSON.stringify([result.output, result.terminal ?? null]);
            const entry = seen.get(key);
            if (entry) entry.points++;
            else seen.set(key, { result, points: 1 });
        }
        return [...seen.values()];
    }

    const dataNames = {
        time_signal: 'time signal and spectrum',
        spectrum: 'spectrum',
        field_snapshot: 'field at a frequency',
        field_series: 'field over time',
        scalar_snapshot: 'density at a frequency',
        scalar_series: 'density over time',
        s_matrix: 'S-matrix',
        active_s_parameters: 'active S-parameters',
        port_signals: 'port signals',
        energy_balance: 'energy balance',
        far_field: 'far field'
    };

    // Ticked jobs, for acting on several at once. Ids of jobs that are gone
    // are ignored rather than pruned.
    const ticked = new SvelteSet<string>();
    const shown = $derived(shownJobs(jobs, selectedJob?.id));
    const chosen = $derived(jobs.filter((job) => ticked.has(job.id)));
    const chosenActive = $derived(chosen.filter(isActive));
    const chosenDone = $derived(chosen.filter((job) => !isActive(job)));
    const allTicked = $derived(jobs.length > 0 && chosen.length === jobs.length);
    let anchor: string | null = null;
    let tickAllBox = $state<HTMLInputElement>();
    $effect(() => {
        if (tickAllBox) tickAllBox.indeterminate = chosen.length > 0 && !allTicked;
    });

    // Shift-click ticks or unticks the range from the last ticked row.
    function tick(job: Job, on: boolean, range: boolean) {
        const from = range && anchor ? jobs.findIndex((other) => other.id === anchor) : -1;
        const to = jobs.findIndex((other) => other.id === job.id);
        const span = from < 0 ? [job] : jobs.slice(Math.min(from, to), Math.max(from, to) + 1);
        for (const each of span) {
            if (on) ticked.add(each.id);
            else ticked.delete(each.id);
        }
        anchor = job.id;
    }

    function tickAll() {
        if (allTicked) ticked.clear();
        else for (const job of jobs) ticked.add(job.id);
    }

    async function settle(work: Promise<unknown>[], verb: string) {
        const failures = (await Promise.allSettled(work)).filter(
            (outcome) => outcome.status === 'rejected'
        );
        if (failures.length) {
            error = `${failures.length} could not be ${verb}: ${errorMessage(failures[0].reason)}`;
        }
    }

    async function removeChosen() {
        const targets = chosenDone;
        const skipped = chosenActive.length;
        const answer = await ask(
            targets.length === 1 ? 'Delete 1 job?' : `Delete ${targets.length} jobs?`,
            `${targets.length === 1 ? 'The job and its results' : `The ${targets.length} jobs and their results`} will be deleted. This cannot be undone.` +
                (skipped
                    ? ` ${skipped} running or queued ${skipped === 1 ? 'job stays' : 'jobs stay'}: cancel ${skipped === 1 ? 'it' : 'them'} first.`
                    : ''),
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer !== 'delete') return;
        error = null;
        await settle(
            targets.map(async (job) => {
                await deleteJob(job.id);
                ticked.delete(job.id);
            }),
            'deleted'
        );
        if (selectedJob && targets.some((job) => job.id === selectedJob.id)) await open(null);
    }

    async function cancelChosen() {
        error = null;
        await settle(
            chosenActive.map((job) => cancelJob(job.id)),
            'cancelled'
        );
    }

    const iconButton = 'btn btn-ghost size-7 px-0';
</script>

<div class="flex h-full min-h-0">
    <div class="grid min-w-0 flex-1 content-start gap-4 overflow-auto p-5">
        <!-- Fixed height, so the selection's buttons appear without a shift. -->
        <div class="flex h-7 items-center gap-3">
            <div class="flex items-center gap-1.5">
                <h2 class="text-base font-semibold">Jobs</h2>
                <Help title="Jobs">
                    <p>A job runs a setup on a snapshot of the project taken when it was queued.</p>
                    <p>
                        A job is <b>outdated</b>
                        once the project has changed since:
                    </p>
                    <ul>
                        <li>
                            <b>Rerun</b>
                            repeats the same snapshot.
                        </li>
                        <li>
                            <b>Run again</b>
                            runs the project as it is now.
                        </li>
                    </ul>
                </Help>
            </div>
            <span class="label">
                {jobs.length}
                {jobs.length === 1 ? 'job' : 'jobs'}{jobs.filter(isActive).length
                    ? ` · ${jobs.filter(isActive).length} active`
                    : ''}
            </span>
            {#if chosen.length}
                <div class="ml-auto flex items-center gap-1">
                    <span class="text-muted mr-1 text-xs">{chosen.length} selected</span>
                    {#if chosenActive.length}
                        <button
                            type="button"
                            class="btn btn-secondary btn-sm"
                            onclick={cancelChosen}>
                            <Icon icon={square} class="size-3.5" /> Cancel {chosenActive.length}
                        </button>
                    {/if}
                    {#if chosenDone.length}
                        <button type="button" class="btn btn-danger btn-sm" onclick={removeChosen}>
                            <Icon icon={trash} class="size-3.5" /> Delete {chosenDone.length}
                        </button>
                    {/if}
                    <button
                        type="button"
                        class="btn btn-ghost btn-sm"
                        onclick={() => ticked.clear()}>
                        Clear
                    </button>
                </div>
            {/if}
        </div>
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}

        {#if jobs.length === 0}
            <p class="text-muted">No jobs yet. Run a setup to start one.</p>
        {:else}
            <!-- Fixed columns, so rows don't reflow as jobs start and finish. -->
            <table class="w-full table-fixed border-collapse text-left">
                <colgroup>
                    <col class="w-10" />
                    <col />
                    <col class="w-40" />
                    <col class="w-26" />
                    <col class="w-20" />
                    <col class="w-[4.5rem]" />
                </colgroup>
                <thead>
                    <tr class="border-line text-muted border-b text-xs">
                        <!-- The whole cell toggles, for an easier target. -->
                        <th
                            class="cursor-pointer py-1.5 pl-3 select-none"
                            onclick={(event) => {
                                if (event.target === event.currentTarget) tickAll();
                            }}>
                            <input
                                bind:this={tickAllBox}
                                type="checkbox"
                                class="block"
                                checked={allTicked}
                                aria-label="Select all jobs"
                                onchange={tickAll} />
                        </th>
                        <th class="min-w-32 px-2 py-1.5 font-medium">Setup</th>
                        <th class="px-2 py-1.5 font-medium">State</th>
                        <th class="px-2 py-1.5 font-medium">Queued</th>
                        <th class="px-2 py-1.5 font-medium">Took</th>
                        <th class="px-2 py-1.5"></th>
                    </tr>
                </thead>
                <tbody>
                    {#each shown as job (job.id)}
                        {@const outdated = isOutdated(job)}
                        <tr
                            class={[
                                'border-line cursor-pointer border-b',
                                job.id === selectedJob?.id ? 'selected-row' : 'hover:bg-row'
                            ]}
                            onclick={() => open(job)}>
                            <!-- Ticking acts without selecting the row; the whole cell ticks. -->
                            <td
                                class="cursor-pointer py-1.5 pl-3 select-none"
                                onclick={(event) => {
                                    event.stopPropagation();
                                    if (event.target === event.currentTarget) {
                                        tick(job, !ticked.has(job.id), event.shiftKey);
                                    }
                                }}>
                                <input
                                    type="checkbox"
                                    class="block"
                                    checked={ticked.has(job.id)}
                                    aria-label="Select job {shortId(job.id)}"
                                    onclick={(event) =>
                                        tick(job, event.currentTarget.checked, event.shiftKey)} />
                            </td>
                            <td class={['py-1.5 pr-2', job.part_of ? 'pl-6' : 'pl-2']}>
                                <div class="flex min-w-0 items-center gap-2">
                                    {#if job.parts?.length}
                                        <ExpandJob {job} />
                                    {/if}
                                    <span class="truncate" title={job.setup_name}>
                                        {job.part_of
                                            ? (parts.get(job.id) ?? 'Part')
                                            : job.setup_name}
                                    </span>
                                    <span
                                        class="text-faint hidden shrink-0 font-mono text-xs xl:inline"
                                        title={job.id}>
                                        {shortId(job.id)}
                                    </span>
                                    {#if outdated}
                                        <span
                                            class="border-warn/50 text-warn shrink-0 rounded border px-1 text-[10px] tracking-wide uppercase"
                                            title="The project changed since this job was queued">
                                            outdated
                                        </span>
                                    {/if}
                                </div>
                                <div class="text-faint truncate text-xs">
                                    {#if job.combination}
                                        combined from {shortId(job.combination.source)}
                                    {:else if job.part_of && job.values?.length}
                                        <span
                                            class="font-mono"
                                            title={job.values
                                                .map(
                                                    (value) => `${value.parameter} = ${value.value}`
                                                )
                                                .join(', ')}>
                                            {pointLabel(job.values)}
                                        </span>
                                    {:else if job.part_of && job.excitations}
                                        {job.excitations.length === 1
                                            ? 'excitation'
                                            : 'excitations'}
                                        {job.excitations
                                            .map(
                                                (id) =>
                                                    store.details?.excitations.find(
                                                        (entry) => entry.id === id
                                                    )?.name ?? id
                                            )
                                            .join(', ')}
                                    {:else}
                                        {solverName(job.solver)}{job.study
                                            ? ` · optimization run, ${job.parts?.length ?? 0} points`
                                            : job.adapt
                                              ? ` · mesh passes, ${job.parts?.length ?? 0} run`
                                              : job.parts
                                                ? ` · split in ${job.parts.length}`
                                                : ''}
                                    {/if}
                                    {#if jobServices().length > 1}
                                        · {jobServiceName(job)}
                                    {/if}
                                </div>
                            </td>
                            <td class="px-2 py-1.5">
                                <JobState state={job.state} queue={job.queue} compact />
                            </td>
                            <td
                                class="text-muted truncate px-2 py-1.5 text-xs whitespace-nowrap"
                                title={formatDateTime(job.submitted_at)}>
                                {formatAgo(job.submitted_at, now())}
                            </td>
                            <td
                                class="text-muted px-2 py-1.5 text-xs whitespace-nowrap tabular-nums">
                                {duration(job)}
                            </td>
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
    </div>

    <PaneResizer pane="form" />
    <aside
        class="border-line max-w-[50%] shrink-0 overflow-auto border-l"
        style:width="{ui.formWidth}px"
        aria-label="Job details">
        {#if selectedJob}
            {@const job = selectedJob}
            {@const state = job.state}
            {@const outdated = isOutdated(job)}
            {@const setupExists = store.details?.setups.some((s) => s.id === job.setup) ?? false}
            <section class="grid grid-cols-1 gap-3 p-5">
                <div class="flex items-center gap-3">
                    <h3 class="font-semibold">{job.setup_name}</h3>
                    <JobState {state} badge />
                </div>
                <span class="text-faint font-mono text-xs break-all">{job.id}</span>
                {#if state.type === 'running'}
                    <p>
                        {phaseLabels[state.progress.phase]}{state.progress.terminal != null
                            ? ` · ${terminalLabel(store.details, state.progress.terminal)}`
                            : ''}{state.progress.fraction != null
                            ? ` · ${Math.round(state.progress.fraction * 100)} %`
                            : ''}
                        {#if state.progress.message && !job.study}<span class="text-muted">
                                · {state.progress.message}
                            </span>{/if}
                    </p>
                {:else if state.type === 'failed'}
                    <p class="text-danger whitespace-pre-line">{state.error}</p>
                {:else if state.type === 'queued' && job.queue}
                    <p>{queueText(job.queue)}</p>
                {/if}
                <dl class="grid grid-cols-[8rem_1fr] gap-y-1 text-xs">
                    <dt class="text-muted">Job service</dt>
                    <dd>{jobServiceName(job)}</dd>
                    {#if isActive(job) && !job.part_of}
                        <dt class="text-muted self-center">Priority</dt>
                        <dd>
                            <DragNumber
                                label="Priority"
                                title="Where the job goes in its service's queue: higher first, and among equal priorities in the order submitted. A running job is not stopped for another. Drag, click to type, or scroll"
                                min={-100}
                                max={100}
                                narrow
                                value={job.priority ?? 0}
                                onchange={(priority) =>
                                    act(() => setJobPriority(job.id, priority))} />
                        </dd>
                    {:else if job.priority}
                        <dt class="text-muted">Priority</dt>
                        <dd class="tabular-nums">{job.priority}</dd>
                    {/if}
                    <dt class="text-muted">Queued</dt>
                    <dd class="font-mono text-xs">{formatDateTime(job.submitted_at)}</dd>
                    {#if 'started_at' in state}
                        <dt class="text-muted">Started</dt>
                        <dd class="font-mono text-xs">{formatDateTime(state.started_at)}</dd>
                    {/if}
                    {#if 'finished_at' in state}
                        <dt class="text-muted">Ended</dt>
                        <dd>
                            <span class="font-mono text-xs">
                                {formatDateTime(state.finished_at)}
                            </span>
                            {#if duration(job) !== '—'}
                                <span class="text-muted">({duration(job)})</span>
                            {/if}
                        </dd>
                    {/if}
                    {#if job.combination}
                        {@const source = sourceOf(job)}
                        <dt class="text-muted">Combines</dt>
                        <dd>
                            {#if source}
                                <button
                                    type="button"
                                    class="text-accent font-mono text-xs hover:underline"
                                    onclick={() => open(source)}>
                                    {shortId(source.id)}
                                </button>
                            {:else}
                                <span class="font-mono text-xs">
                                    {shortId(job.combination.source)}
                                </span>
                                <span class="text-muted">(deleted)</span>
                            {/if}
                            <ul class="text-xs">
                                {#each job.combination.drives as drive, index (index)}
                                    <li>
                                        {terminalLabel(store.details, {
                                            excitation: drive.excitation,
                                            mode: drive.mode ?? 0
                                        })}
                                        <span class="text-muted">
                                            × {drive.amplitude ?? '1'}, delayed {drive.delay ?? '0'}
                                            {timeUnits[store.details?.units.time ?? 'ns']}
                                        </span>
                                    </li>
                                {/each}
                            </ul>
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
                {#if job.study}
                    <StudyView {job} {store} />
                {/if}
                {#if job.adapt}
                    <AdaptationView {job} {store} />
                {/if}
                {#if !isActive(job)}
                    {@const again = job.study
                        ? job.optimization != null &&
                          (store.details?.optimizations.some((o) => o.id === job.optimization) ??
                              false)
                        : setupExists}
                    <div class="flex gap-2">
                        <button type="button" class="btn btn-secondary" onclick={() => rerun(job)}>
                            <Icon icon={rotate} class="size-3.5" /> Rerun
                        </button>
                        {#if combinable && !combining && !job.study && !job.adapt}
                            <button
                                type="button"
                                class="btn btn-secondary"
                                title="Combine this job's runs as if their terminals had been driven together"
                                onclick={startCombining}>
                                <Icon icon={merge} class="size-3.5" /> Combine
                            </button>
                        {/if}
                        {#if outdated && again}
                            <button
                                type="button"
                                class="btn btn-primary"
                                onclick={() => runCurrent(job)}>
                                <Icon icon={play} class="size-3.5" /> Run again with the current project
                            </button>
                        {/if}
                    </div>
                {/if}
                {#if combining}
                    <form
                        class="border-line grid gap-2 rounded border p-3"
                        aria-label="Combine runs"
                        onsubmit={(event) => {
                            event.preventDefault();
                            combine(job);
                        }}>
                        <div class="flex items-center gap-1.5">
                            <h4 class="eyebrow">Combine runs</h4>
                            <Help title="Combine runs">
                                <p>
                                    Each run scaled and delayed, then summed, as if the terminals
                                    had been driven together.
                                </p>
                                <p>Needs a linear, time-invariant structure.</p>
                            </Help>
                        </div>
                        <table class="text-xs">
                            <thead class="text-muted text-left">
                                <tr>
                                    <th class="py-1 font-normal">Terminal</th>
                                    <th class="px-1 py-1 font-normal">Amplitude</th>
                                    <th class="py-1 font-normal">
                                        Delay ({timeUnits[store.details?.units.time ?? 'ns']})
                                    </th>
                                </tr>
                            </thead>
                            <tbody>
                                {#each drafts as draft, index (index)}
                                    <tr>
                                        <td class="py-0.5 pr-1">
                                            <label class="flex items-center gap-1.5">
                                                <input type="checkbox" bind:checked={draft.on} />
                                                {terminalLabel(store.details, draft.terminal)}
                                            </label>
                                        </td>
                                        <td class="px-1 py-0.5">
                                            <input
                                                class="control w-full px-1.5 py-0.5 font-mono"
                                                aria-label="Amplitude"
                                                disabled={!draft.on}
                                                bind:value={draft.amplitude} />
                                        </td>
                                        <td class="py-0.5">
                                            <input
                                                class="control w-full px-1.5 py-0.5 font-mono"
                                                aria-label="Delay"
                                                disabled={!draft.on}
                                                bind:value={draft.delay} />
                                        </td>
                                    </tr>
                                {/each}
                            </tbody>
                        </table>
                        <label class="grid gap-1 text-xs">
                            <span class="text-muted">Spectra divided by</span>
                            <select class="control" bind:value={referenceSignal}>
                                <option value={null}>the first drive's signal</option>
                                {#each store.details?.signals ?? [] as signal (signal.id)}
                                    <option value={signal.id}>{signal.name}</option>
                                {/each}
                            </select>
                        </label>
                        <div class="flex gap-2">
                            <button
                                type="submit"
                                class="btn btn-primary"
                                disabled={!drafts.some((draft) => draft.on)}>
                                Combine
                            </button>
                            <button
                                type="button"
                                class="btn btn-secondary"
                                onclick={() => (combining = false)}>
                                Cancel
                            </button>
                        </div>
                    </form>
                {/if}
                {#if results}
                    <div class="grid gap-1">
                        <h4 class="eyebrow">Results</h4>
                        <ul class="text-xs">
                            {#each perOutput(results.outputs) as { result, points }, index (index)}
                                <li>
                                    <span class="font-medium">{result.name}</span>
                                    {#if result.terminal != null}<span class="text-muted">
                                            · {terminalLabel(store.details, result.terminal)}
                                        </span>{/if}
                                    <span class="text-faint">
                                        · {dataNames[result.data.type]}{points > 1
                                            ? `, at ${points} points`
                                            : ''}
                                    </span>
                                </li>
                            {/each}
                        </ul>
                        {#if results.diagnostics?.length}
                            <h4 class="eyebrow mt-2">Solver data</h4>
                            <ul class="text-xs">
                                {#each results.diagnostics as diagnostic, index (index)}
                                    <li>
                                        <span class="font-medium">{diagnostic.name}</span>
                                        <span class="text-muted">
                                            · {diagnostic.terminal != null
                                                ? terminalLabel(store.details, diagnostic.terminal)
                                                : 'whole job'}
                                        </span>
                                    </li>
                                {/each}
                            </ul>
                        {/if}
                        <a
                            class="text-accent text-xs hover:underline"
                            href="/projects/{store.id}/results?job={job.id}">
                            Show the results
                        </a>
                    </div>
                {/if}
            </section>
        {:else}
            <p class="text-muted p-5">
                {jobs.length ? 'Select a job to see its details.' : 'Jobs you run appear here.'}
            </p>
        {/if}
    </aside>
</div>
