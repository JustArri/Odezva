<script lang="ts">
    import { pointLabel as valuesLabel } from '$lib/units';
    import { terminalLabel } from '$lib/excitations';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import * as api from '$lib/generated/runtime/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { Job, JobSnapshot, ResultsArrayRef } from '$lib/generated/runtime/models';
    import { outputParameters, outputQuantity } from '$lib/outputs';
    import { isOutdated, projectJobs, shortId } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { formatAgo, now } from '$lib/time.svelte';
    import DiagnosticView from './DiagnosticView.svelte';
    import ResultView from './ResultView.svelte';
    import SweepOverlay from './SweepOverlay.svelte';

    let { store }: { store: ProjectStore } = $props();

    const finished = $derived(projectJobs(store.id).filter((job) => job.state.type === 'finished'));
    // `?job=` picks the job, newest finished by default; `?id=` the result,
    // or `?diagnostic=` one of the solver's diagnostics.
    const job = $derived(
        finished.find((candidate) => candidate.id === page.url.searchParams.get('job')) ??
            finished[0] ??
            null
    );
    const resultIndex = $derived(Number(page.url.searchParams.get('id') ?? 0) || 0);
    const diagnosticIndex = $derived.by(() => {
        const value = page.url.searchParams.get('diagnostic');
        return value == null ? null : Number(value) || 0;
    });

    // In a sweep job, `?point=` picks the point whose results are listed.
    const point = $derived(Number(page.url.searchParams.get('point') ?? 0) || 0);

    function show(next: Job | null, index = 0, diagnostic = false, at = point) {
        const params = new URLSearchParams();
        if (next) params.set('job', next.id);
        if (next && next.id === job?.id && at) params.set('point', String(at));
        if (diagnostic) params.set('diagnostic', String(index));
        else if (index) params.set('id', String(index));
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

    // Snapshots never change either: what each output was set to.
    const snapshots = new Map<string, Promise<JobSnapshot>>();
    let snapshot = $state.raw<JobSnapshot | null>(null);
    $effect(() => {
        const id = job?.id;
        snapshot = null;
        if (!id) return;
        let current = true;
        let entry = snapshots.get(id);
        if (!entry) {
            entry = api.snapshot(id).then((response) => ok(response).data);
            snapshots.set(id, entry);
            entry.catch(() => snapshots.delete(id));
        }
        entry
            .then((loaded) => {
                if (current) snapshot = loaded;
            })
            .catch(() => {});
        return () => {
            current = false;
        };
    });

    const points = $derived(results?.points ?? []);
    /** Whether an entry is listed: in a sweep job, the chosen point's. */
    const listed = (entry: { point?: number | null }) =>
        points.length === 0 || entry.point === point;
    const pointLabel = (index: number) => valuesLabel(points[index] ?? []);
    /** The first listed result or diagnostic, for a newly chosen point. */
    function showPoint(at: number) {
        const first = results?.outputs.findIndex((entry) => entry.point === at) ?? -1;
        return show(job, Math.max(first, 0), false, at);
    }

    const diagnostics = $derived(results?.diagnostics ?? []);
    const diagnostic = $derived(
        diagnosticIndex == null ? null : (diagnostics[diagnosticIndex] ?? null)
    );
    const result = $derived(
        diagnostic ? null : (results?.outputs[resultIndex] ?? results?.outputs.find(listed) ?? null)
    );
    const snapshotOutput = $derived(
        snapshot?.outputs.find((entry) => entry.id === result?.output) ?? null
    );
    // The field a monitor recorded, which names its components.
    const field = $derived(
        snapshotOutput?.kind.type === 'field_monitor' ? snapshotOutput.kind.field : null
    );
    const parameters = $derived.by(() => {
        const output = snapshotOutput;
        if (!output || !snapshot) return [];
        const own = outputParameters(output.kind, snapshot.units, snapshot.excitations);
        // The project holds copy 0; its copy node places the others.
        return result?.copy
            ? [{ label: 'Copy', value: `${result.copy}; places are copy 0's` }, ...own]
            : own;
    });
    /** What a result's output measures, once the job's snapshot is in. */
    function quantity(output: number): string | null {
        const kind = snapshot?.outputs.find((entry) => entry.id === output)?.kind;
        return kind ? outputQuantity(kind) : null;
    }
    const kinds = {
        time_signal: 'time signal',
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
</script>

<div class="flex h-full min-h-0 flex-col">
    <div class="border-line flex flex-wrap items-center gap-3 border-b px-5 py-3">
        <h2 class="text-base font-semibold">Results</h2>
        {#if finished.length}
            <label class="flex items-center gap-2 text-xs">
                <span class="text-muted">of</span>
                <select
                    class="control"
                    value={job?.id}
                    onchange={(event) =>
                        show(finished.find((j) => j.id === event.currentTarget.value) ?? null)}>
                    {#each finished as option (option.id)}
                        <option value={option.id}>
                            {option.setup_name} · {shortId(option.id)}{option.combination
                                ? ` (combined from ${shortId(option.combination.source)})`
                                : ''} · {formatAgo(option.submitted_at, now())}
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
    </div>

    {#if points.length}
        <div class="border-line flex flex-wrap items-center gap-3 border-b px-5 py-2 text-xs">
            <label class="flex items-center gap-2">
                <span class="text-muted">Sweep point</span>
                <select
                    class="control"
                    value={point}
                    onchange={(event) => showPoint(Number(event.currentTarget.value))}>
                    {#each points.keys() as index (index)}
                        <option value={index}>{index} · {pointLabel(index)}</option>
                    {/each}
                </select>
            </label>
            <span class="text-faint">
                {points.length} points; a point that failed has no results.
            </span>
        </div>
    {/if}
    {#if results?.warnings?.length}
        <ul
            class="border-line text-warn max-h-32 shrink-0 overflow-auto border-b px-5 py-2 text-xs"
            aria-label="Warnings">
            {#each results.warnings as warning, index (index)}
                <li>{warning}</li>
            {/each}
        </ul>
    {/if}
    {#if !finished.length}
        <p class="text-muted p-5">No results yet: they appear here when a job finishes.</p>
    {:else if error}
        <p class="text-danger p-5">{error}</p>
    {:else if !results}
        <p class="text-muted p-5">Loading…</p>
    {:else if !results.outputs.length && !diagnostics.length}
        <p class="text-muted p-5">This job produced no results.</p>
    {:else}
        <div class="flex min-h-0 flex-1">
            <ul class="border-line w-56 shrink-0 overflow-auto border-r py-2" aria-label="Results">
                {#each results.outputs as entry, index (index)}
                    {#if listed(entry)}
                        <li>
                            <button
                                type="button"
                                class={[
                                    'w-full px-4 py-1.5 text-left',
                                    entry === result ? 'selected-row' : 'hover:bg-row'
                                ]}
                                aria-current={entry === result}
                                onclick={() => show(job, index)}>
                                <div class="truncate">{entry.name}</div>
                                <div class="text-faint truncate text-xs">
                                    {[
                                        entry.terminal != null &&
                                            terminalLabel(store.details, entry.terminal),
                                        quantity(entry.output),
                                        kinds[entry.data.type]
                                    ]
                                        .filter(Boolean)
                                        .join(' · ')}
                                </div>
                            </button>
                        </li>
                    {/if}
                {/each}
                {#if diagnostics.length}
                    <li class="eyebrow px-4 pt-4 pb-1">Solver data</li>
                    {#each diagnostics as entry, index (index)}
                        {#if listed(entry)}
                            <li>
                                <button
                                    type="button"
                                    class={[
                                        'w-full px-4 py-1.5 text-left',
                                        entry === diagnostic ? 'selected-row' : 'hover:bg-row'
                                    ]}
                                    aria-current={entry === diagnostic}
                                    onclick={() => show(job, index, true)}>
                                    <div class="truncate">{entry.name}</div>
                                    <div class="text-faint truncate text-xs">
                                        {entry.terminal != null
                                            ? terminalLabel(store.details, entry.terminal)
                                            : 'whole job'}
                                    </div>
                                </button>
                            </li>
                        {/if}
                    {/each}
                {/if}
            </ul>
            <!-- Results keep their own margin, so a map can run to the edges. -->
            <div class="min-w-0 flex-1 overflow-auto">
                {#if job && diagnostic}
                    {#key `${job.id}/d${diagnostics.indexOf(diagnostic)}`}
                        <div class="p-5"><DiagnosticView {store} {job} result={diagnostic} /></div>
                    {/key}
                {:else if job && result}
                    {#key `${job.id}/${results.outputs.indexOf(result)}`}
                        <ResultView
                            {store}
                            {job}
                            {result}
                            {parameters}
                            {field}
                            snapshotUnits={snapshot?.units} />
                        {#if points.length}
                            <SweepOverlay {store} {job} {results} {result} />
                        {/if}
                    {/key}
                {/if}
            </div>
        </div>
    {/if}
</div>
