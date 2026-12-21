<script lang="ts">
    import MaskGrid from './MaskGrid.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { Job, Study } from '$lib/generated/runtime/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import {
        approveBatch,
        cancelJob,
        closeStudy,
        continueStudy,
        isActive,
        studyRecord
    } from '$lib/state/jobs.svelte';
    import { grouped } from '$lib/state/history.svelte';
    import { ask } from '$lib/state/dialog.svelte';
    import { formatPoint, formatValue } from '$lib/units';
    import Plot from './Plot.svelte';

    let { job, store }: { job: Job; store: ProjectStore } = $props();

    let study = $state<Study | null>(null);
    let error = $state<string | null>(null);
    /** The proposed batch as edited, value by value. */
    let draft = $state<string[][] | null>(null);
    /** The draft has been changed, so a refetch keeps it. */
    let editing = $state(false);

    // The record changes as points are scored, which the job's progress
    // message says; refetched then.
    const version = $derived(
        `${job.id} ${job.state.type} ${job.state.type === 'running' ? job.state.progress.message : ''}`
    );
    $effect(() => {
        void version;
        const id = job.id;
        let current = true;
        studyRecord(id)
            .then((record) => {
                if (!current) return;
                study = record;
                const proposal = record.proposal;
                const proposed = JSON.stringify(proposal?.map((p) => p.map((v) => v.value)));
                if (!proposal) draft = null;
                else if (JSON.stringify(draft) !== proposed && !editing) {
                    draft = proposal.map((point) => point.map((value) => value.value));
                }
            })
            .catch((failure) => {
                if (current) error = errorMessage(failure);
            });
        return () => {
            current = false;
        };
    });

    /** A goal's number, or its expression as written. */
    const goalNumber = (value: number | string) =>
        typeof value === 'number' ? formatValue(value) : value;

    const best = $derived(study?.best != null ? study.evaluations[study.best] : null);

    /** Why it took no more points, in words; a client's run ends at its budget unrecorded. */
    const stopReason = $derived.by(() => {
        const stop = study?.stopped;
        switch (stop?.type) {
            case 'budget':
                return `its budget of ${study!.budget} points ran out`;
            case 'batch':
                return `the search's next batch of ${stop.needed} points did not fit the ${stop.room} the budget left`;
            case 'converged':
                return `the search converged: it shrank below its tolerance of ${study!.search?.tolerance}`;
            case 'met':
                return 'a point met every goal';
            case 'closed':
                return 'closed by hand';
            case 'failed':
                return `the search's points could not run: ${stop.error}`;
            case 'interrupted':
                return 'its job service stopped';
        }
        if (job.state.type === 'running') return null;
        if (study?.budget != null && study.evaluations.length >= study.budget) {
            return `its budget of ${study.budget} points ran out`;
        }
        return study?.closed ? (study.converged ? 'the search converged' : 'closed') : null;
    });
    /** The best point's goals as verified, or as its own setup measured them. */
    const shown = $derived(best?.verified?.report ?? best?.report);
    const costs = $derived(
        study?.evaluations.map((evaluation) => evaluation.cost ?? Number.NaN) ?? []
    );
    const verifiedCosts = $derived(
        study?.evaluations.map((evaluation) => evaluation.verified?.cost ?? Number.NaN) ?? []
    );
    /** The lowest of `values` up to each point; `NaN` before the first. */
    const lowestSoFar = (values: number[]) => {
        let lowest = Infinity;
        return values.map((value) => {
            if (Number.isFinite(value)) lowest = Math.min(lowest, value);
            return Number.isFinite(lowest) ? lowest : Number.NaN;
        });
    };
    const bestSoFar = $derived(lowestSoFar(costs));
    const names = $derived(
        (study?.search
            ? [
                  ...study.search.parameters.map((p) => p.parameter),
                  ...(study.search.masks ?? []).map((m) => m.mask)
              ]
            : null) ??
            study?.evaluations[0]?.values.map((v) => v.parameter) ??
            []
    );

    // Each scored point's cost against one parameter; a mask has no one number.
    const numeric = $derived(
        names.filter(
            (name) =>
                !study?.search?.masks?.some((m) => m.mask === name) &&
                !store.details?.masks.some((m) => m.name === name)
        )
    );
    let against = $state<string | null>(null);
    const parameter = $derived(against ?? numeric[0] ?? null);
    const scatter = $derived.by(() => {
        if (!study || parameter == null) return null;
        const rows = study.evaluations
            .map((evaluation) => ({
                x: Number(evaluation.values.find((v) => v.parameter === parameter)?.value),
                y: evaluation.cost ?? Number.NaN
            }))
            .filter((row) => Number.isFinite(row.x) && Number.isFinite(row.y))
            .sort((a, b) => a.x - b.x || a.y - b.y)
            // A value run twice shows its lowest cost.
            .filter((row, index, sorted) => index === 0 || sorted[index - 1].x !== row.x);
        if (rows.length < 2) return null;
        return {
            x: Float64Array.from(rows, (row) => row.x),
            y: Float64Array.from(rows, (row) => row.y)
        };
    });

    async function act(work: () => Promise<Study | void>) {
        error = null;
        try {
            const record = await work();
            if (record) study = record;
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const approve = (edited: boolean) =>
        act(async () => {
            const points =
                edited && draft && study?.proposal
                    ? draft.map((point, index) =>
                          point.map((value, at) => ({
                              parameter: study!.proposal![index][at].parameter,
                              value: value.trim()
                          }))
                      )
                    : undefined;
            editing = false;
            return approveBatch(job.id, points);
        });

    const reject = () =>
        act(async () => {
            editing = false;
            return approveBatch(job.id, []);
        });

    const close = () => act(() => closeStudy(job.id));
    const resume = () =>
        act(async () => {
            await continueStudy(job.id);
            return studyRecord(job.id);
        });

    /** The point to stop at: the best, or before any is verified, the lowest cost. */
    const pick = $derived.by(() => {
        if (study?.best != null) return study.best;
        let lowest: number | null = null;
        costs.forEach((cost, index) => {
            if (Number.isFinite(cost) && (lowest == null || cost < costs[lowest])) lowest = index;
        });
        return lowest;
    });

    const algorithmLabels: Record<string, string> = {
        nelder_mead: 'Nelder–Mead',
        cma_es: 'CMA-ES',
        genetic: 'Genetic'
    };

    /** A mask's value as every cell's state, drawn on the project's mask of that name. */
    function maskCells(name: string, value: string) {
        const mask = store.details?.masks.find((entry) => entry.name === name);
        if (!mask || value.length !== mask.free) return null;
        const states = mask.free_cell.map((free) =>
            Math.max(0, '0123456789abcdefghijklmnopqrstuvwxyz'.indexOf(value[free]))
        );
        return { mask, states };
    }

    /** Applies point `index`'s values to the project; with `stop`, cancels the run first. */
    async function applyPoint(index: number, stop = false) {
        const point = study?.evaluations[index];
        if (!point) return;
        const list = point.values.map((v) => `${v.parameter} = ${v.value}`).join(', ');
        const unverified = study?.verify != null && point.verified?.cost == null;
        const answer = await ask(
            stop ? `Stop the run and apply point ${index + 1}?` : `Apply point ${index + 1}?`,
            `${stop ? 'Its running points are cancelled, and the' : 'The'} project's ${point.values.some((v) => maskCells(v.parameter, v.value)) ? 'values' : 'parameters'} become ${list}.${unverified ? ' The point is not verified.' : ''} Undo brings them back.`,
            [{ label: stop ? 'Stop and apply' : 'Apply', value: 'apply' }]
        );
        if (answer !== 'apply') return;
        await act(async () => {
            if (stop) await cancelJob(job.id);
            // One step, which one undo takes back.
            await grouped(store.id, `Apply point ${index + 1}`, async () => {
                for (const value of point.values) {
                    const mask = store.details?.masks.find((m) => m.name === value.parameter);
                    if (mask) {
                        await edits.masks.update(store, mask.id, { value: value.value });
                        continue;
                    }
                    const parameter = store.details?.parameters.find(
                        (p) => p.name === value.parameter
                    );
                    if (!parameter)
                        throw new Error(`The project has no parameter ‘${value.parameter}’`);
                    await edits.parameters.update(store, parameter.id, { expression: value.value });
                }
            });
        });
    }

    const stateLabel = (evaluation: Study['evaluations'][number]) => {
        const state = evaluation.state;
        if (state.type === 'waiting') {
            return state.cost ? 'waits for its cost' : `waits for ${state.told.join(', ')}`;
        }
        return state.type;
    };
</script>

<div class="grid grid-cols-1 gap-3">
    <h4 class="eyebrow">Optimization run</h4>
    {#if study}
        <dl class="grid grid-cols-[8rem_1fr] gap-y-1 text-xs">
            <dt class="text-muted">Points</dt>
            <dd>
                {study.evaluations.length}{study.budget != null
                    ? ` of at most ${study.budget}`
                    : ''}
            </dd>
            {#if job.state.type === 'running'}
                <dt class="text-muted">Scored</dt>
                <dd>{study.evaluations.filter((e) => e.state.type === 'done').length}</dd>
                <dt class="text-muted">Running</dt>
                <dd>
                    {study.evaluations.filter((e) =>
                        ['queued', 'running', 'waiting'].includes(e.state.type)
                    ).length}
                </dd>
                {#if best}
                    <dt class="text-muted">Best cost</dt>
                    <dd>{formatValue(best.cost ?? Number.NaN)} (point {study.best! + 1})</dd>
                {/if}
            {/if}
            {#if stopReason}
                <dt class="text-muted">Stopped</dt>
                <dd>{stopReason}</dd>
            {/if}
            {#if study.search}
                <dt class="text-muted">Search</dt>
                <dd>
                    {algorithmLabels[study.search.algorithm] ?? study.search.algorithm}{study.search
                        .assisted
                        ? ', assisted'
                        : ''}{study.converged ? ' · converged' : ''}
                </dd>
            {/if}
            {#if study.verify != null}
                <dt class="text-muted">Verified</dt>
                <dd>
                    {study.evaluations.filter((e) => e.verified).length} points; the best of each batch{study.verify >
                    1
                        ? ` (up to ${study.verify})`
                        : ''}
                </dd>
            {/if}
            {#if study.met}
                <dt class="text-muted">Goals</dt>
                <dd class="text-ok">every goal met; it took no more points</dd>
            {:else if study.closed && !study.converged}
                <dt class="text-muted">Closed</dt>
                <dd>takes no more points</dd>
            {/if}
        </dl>

        {#if costs.some(Number.isFinite)}
            <div class="grid gap-1">
                <h5 class="label">Cost per point</h5>
                <Plot
                    x={costs.map((_, index) => index + 1)}
                    series={[
                        { label: 'cost', values: costs, markers: true },
                        { label: 'best so far', values: bestSoFar },
                        ...(study.verify != null
                            ? [{ label: 'verified', values: verifiedCosts, markers: true }]
                            : [])
                    ]}
                    xLabel="point number"
                    yLabel="cost"
                    height={180} />
            </div>
        {/if}

        {#if scatter && parameter != null}
            <div class="grid gap-1">
                <div class="flex items-center gap-2">
                    <h5 class="label">Cost against</h5>
                    {#if numeric.length > 1}
                        <select
                            class="control h-7 text-xs"
                            aria-label="Cost against"
                            value={parameter}
                            onchange={(event) => (against = event.currentTarget.value)}>
                            {#each numeric as name (name)}
                                <option value={name}>{name}</option>
                            {/each}
                        </select>
                    {:else}
                        <span class="font-mono text-xs">{parameter}</span>
                    {/if}
                </div>
                <Plot
                    x={scatter.x}
                    series={[{ label: 'cost', values: scatter.y, markers: true }]}
                    xLabel="value of {parameter}"
                    yLabel="cost"
                    height={180} />
            </div>
        {/if}

        {#if best}
            <div class="grid gap-1">
                <h4 class="eyebrow">Best point (#{study.best! + 1})</h4>
                <ul class="text-xs">
                    {#each best.values as value (value.parameter)}
                        {@const cells = maskCells(value.parameter, value.value)}
                        <li class="flex flex-wrap items-center gap-2">
                            {#if cells}
                                <span class="font-mono">{value.parameter} =</span>
                                <MaskGrid
                                    size={cells.mask.size}
                                    states={cells.states}
                                    levels={cells.mask.levels ?? 2}
                                    cell={8} />
                                <span class="text-muted min-w-0 font-mono break-all">
                                    {value.value}
                                </span>
                            {:else}
                                <span class="font-mono" title={value.value}>
                                    {value.parameter} = {formatPoint(value.value)}
                                </span>
                            {/if}
                        </li>
                    {/each}
                </ul>
                {#if best.verified?.report}
                    <p class="text-xs">
                        Cost {formatValue(best.verified.cost ?? Number.NaN)} verified, {formatValue(
                            best.report?.cost ?? Number.NaN
                        )} on its own setup
                    </p>
                {:else}
                    <p class="text-xs">
                        Cost {formatValue(best.cost ?? Number.NaN)}{best.cost_told ? ' (told)' : ''}
                    </p>
                {/if}
                {#if shown?.goals.length}
                    <table class="text-xs">
                        <thead class="text-muted text-left">
                            <tr>
                                <th class="font-normal">Goal</th>
                                <th class="font-normal">Measured</th>
                                {#if best.verified?.report}
                                    <th class="font-normal">Coarse</th>
                                {/if}
                                <th class="font-normal">Miss</th>
                                <th class="font-normal">Cost</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each shown.goals as goal, index (index)}
                                {@const coarse = best.verified?.report
                                    ? best.report?.goals[index]
                                    : undefined}
                                {@const operator = study.goals[index]?.operator}
                                <tr>
                                    <td>
                                        {index + 1}
                                        <span class="text-muted">
                                            {operator}{operator !== 'minimize' &&
                                            operator !== 'maximize'
                                                ? ` ${goalNumber(study.goals[index]?.target ?? 0)}`
                                                : ''}
                                        </span>
                                    </td>
                                    <td class="tabular-nums">
                                        {goal.min === goal.max
                                            ? formatValue(goal.min)
                                            : `${formatValue(goal.min)} … ${formatValue(goal.max)}`}
                                    </td>
                                    {#if best.verified?.report}
                                        <td class="text-muted tabular-nums">
                                            {coarse
                                                ? coarse.min === coarse.max
                                                    ? formatValue(coarse.min)
                                                    : `${formatValue(coarse.min)} … ${formatValue(coarse.max)}`
                                                : ''}
                                        </td>
                                    {/if}
                                    <td class="tabular-nums">{formatValue(goal.violation)}</td>
                                    <td class="tabular-nums">{formatValue(goal.cost)}</td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                {/if}
                <div>
                    <button
                        type="button"
                        class="btn btn-secondary btn-sm"
                        onclick={() => applyPoint(study?.best ?? 0)}>
                        Apply to the project
                    </button>
                </div>
            </div>
        {/if}

        {#if study.proposal && draft && isActive(job)}
            <form
                class="border-accent/50 grid gap-2 rounded border p-3"
                aria-label="Proposed batch"
                onsubmit={(event) => {
                    event.preventDefault();
                    approve(true);
                }}>
                <h4 class="eyebrow">Proposed batch</h4>
                <p class="text-muted text-xs">
                    The algorithm waits for approval. Change values to run other points in their
                    place.
                </p>
                <table class="text-xs">
                    <thead class="text-muted text-left">
                        <tr>
                            <th class="font-normal">#</th>
                            {#each names as name (name)}
                                <th class="px-1 font-normal">{name}</th>
                            {/each}
                        </tr>
                    </thead>
                    <tbody>
                        {#each draft as point, index (index)}
                            <tr>
                                <td class="text-muted">{index + 1}</td>
                                {#each point.keys() as at (at)}
                                    <td class="px-1 py-0.5">
                                        <input
                                            class="control w-full px-1.5 py-0.5 font-mono"
                                            aria-label="{names[at]} of point {index + 1}"
                                            bind:value={draft[index][at]}
                                            oninput={() => (editing = true)} />
                                    </td>
                                {/each}
                            </tr>
                        {/each}
                    </tbody>
                </table>
                <div class="flex flex-wrap gap-2">
                    <button type="submit" class="btn btn-primary btn-sm">Run the batch</button>
                    <button
                        type="button"
                        class="btn btn-secondary btn-sm"
                        title="Counts the proposed points as failed; the algorithm proposes others"
                        onclick={reject}>
                        Reject
                    </button>
                </div>
            </form>
        {/if}

        {#if isActive(job) && !study.closed}
            <div class="flex flex-wrap gap-2">
                {#if pick != null}
                    <button
                        type="button"
                        class="btn btn-primary btn-sm"
                        title="Cancels the run and sets the project's parameters to this point's values"
                        onclick={() => applyPoint(pick!, true)}>
                        Stop and apply point {pick + 1}
                    </button>
                {/if}
                <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    title="Takes no more points; the run ends once those running have"
                    onclick={close}>
                    Close the run
                </button>
            </div>
        {:else if job.state.type === 'cancelled'}
            <div>
                <button
                    type="button"
                    class="btn btn-secondary btn-sm"
                    title="Goes on where it stopped, from its best point; points the cancel cut off do not count against the budget"
                    onclick={resume}>
                    Continue the run
                </button>
            </div>
        {/if}

        {#if study.evaluations.length}
            <details class="text-xs">
                <summary class="cursor-pointer">Every point</summary>
                <table class="mt-1 w-full">
                    <thead class="text-muted text-left">
                        <tr>
                            <th class="font-normal">#</th>
                            {#each names as name (name)}
                                <th class="px-1 font-normal">{name}</th>
                            {/each}
                            <th class="font-normal">Cost</th>
                            {#if study.verify != null}
                                <th class="font-normal">Verified</th>
                            {/if}
                        </tr>
                    </thead>
                    <tbody>
                        {#each study.evaluations as evaluation, index (index)}
                            <tr class={index === study.best ? 'text-accent' : ''}>
                                <td>{index + 1}</td>
                                {#each evaluation.values as value (value.parameter)}
                                    {@const cells = maskCells(value.parameter, value.value)}
                                    <td class="px-1 text-right font-mono" title={value.value}>
                                        {#if cells}
                                            <span class="inline-flex py-0.5 align-middle">
                                                <MaskGrid
                                                    size={cells.mask.size}
                                                    states={cells.states}
                                                    levels={cells.mask.levels ?? 2}
                                                    cell={Math.max(
                                                        2,
                                                        Math.floor(
                                                            40 / Math.max(...cells.mask.size)
                                                        )
                                                    )} />
                                            </span>
                                        {:else}
                                            {formatPoint(value.value)}
                                        {/if}
                                    </td>
                                {/each}
                                <td
                                    class="tabular-nums"
                                    title={evaluation.error ??
                                        (evaluation.corrected_by != null
                                            ? `Corrected by point ${evaluation.corrected_by + 1}; measured ${formatValue(evaluation.report?.cost ?? Number.NaN)}`
                                            : undefined)}>
                                    {evaluation.cost != null
                                        ? formatValue(evaluation.cost)
                                        : stateLabel(evaluation)}{evaluation.corrected_by != null
                                        ? '*'
                                        : ''}
                                </td>
                                {#if study.verify != null}
                                    <td
                                        class="tabular-nums"
                                        title={evaluation.verified?.error ?? undefined}>
                                        {evaluation.verified
                                            ? evaluation.verified.cost != null
                                                ? formatValue(evaluation.verified.cost)
                                                : evaluation.verified.state.type
                                            : ''}
                                    </td>
                                {/if}
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </details>
        {/if}
    {:else if !error}
        <p class="text-muted text-xs">Loading the record…</p>
    {/if}
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
</div>
