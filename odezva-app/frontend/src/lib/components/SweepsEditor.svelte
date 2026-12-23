<script lang="ts">
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import { goto } from '$app/navigation';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        Combine,
        SweepInfo,
        SweepValues,
        SweptParameter
    } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { RunRefused, runSweep } from '$lib/state/jobs.svelte';
    import type { SplitBy } from '$lib/generated/runtime/models';
    import { jobServices } from '$lib/state/jobServices.svelte';
    import { hostsSolver } from '$lib/state/solvers.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import { describeTarget } from '$lib/issues';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { constant } from '$lib/geometry';
    import { formatNumber } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import TextCell from './TextCell.svelte';
    import Help from './Help.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const sweeps = $derived(details.sweeps);
    const sweep = $derived(sweeps.find((entry) => entry.id === selectedId()) ?? null);
    let error = $state<string | null>(null);
    let busy = $state(false);
    /** How each point runs: whole, or split by runs or band. */
    let pointSplit = $state<'none' | SplitBy>('none');

    type Mode = 'count' | 'log' | 'step' | 'list';
    const modes: Record<Mode, string> = {
        count: 'From–to, count',
        log: 'From–to, count, log',
        step: 'From–to, step',
        list: 'List'
    };
    const mode = (values: SweepValues): Mode =>
        'list' in values
            ? 'list'
            : 'step' in values
              ? 'step'
              : values.spacing === 'log'
                ? 'log'
                : 'count';

    /** A parameter's own value, to start a range from. */
    function start(name: string): number {
        const parameter = details.parameters.find((entry) => entry.name === name);
        return (parameter && constant(parameter.value)) ?? 1;
    }

    function values(name: string, kind: Mode, from?: SweepValues): SweepValues {
        const list = from && 'list' in from ? from.list : null;
        const low = from && 'from' in from ? from.from : start(name);
        const high = from && 'to' in from ? from.to : 2 * low || 1;
        switch (kind) {
            case 'list':
                return { list: list ?? [formatNumber(low), formatNumber(high)] };
            case 'count':
                return { from: low, to: high, count: 5 };
            case 'log': {
                // Equal ratios need one sign and no zero.
                const from = low > 0 ? low : 1;
                return { from, to: high > from ? high : 10 * from, count: 5, spacing: 'log' };
            }
            case 'step':
                return { from: low, to: high, step: (high - low) / 4 || 1 };
        }
    }

    function summary(entry: SweepInfo): string {
        const names = entry.parameters.map((swept) => swept.parameter).join(', ');
        const setup = details.setups.find((s) => s.id === entry.setup)?.name ?? '?';
        return `${names} · ${entry.points} ${entry.points === 1 ? 'point' : 'points'} · ${setup}`;
    }

    async function run(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const add = () =>
        run(async () => {
            const setup = details.setups[0];
            const parameter = details.parameters[0];
            if (!setup || !parameter) {
                throw new Error('A sweep needs a setup to run and a parameter to sweep.');
            }
            const created = await edits.sweeps.create(store, {
                name: freshName('sweep', sweeps),
                setup: setup.id,
                parameters: [{ parameter: parameter.name, values: values(parameter.name, 'count') }]
            });
            await select(store.id, 'sweeps', created);
        });

    const setParameters = (target: SweepInfo, parameters: SweptParameter[]) =>
        run(() => edits.sweeps.update(store, target.id, { parameters }));

    function replace(target: SweepInfo, index: number, swept: SweptParameter) {
        const parameters = target.parameters.slice();
        parameters[index] = swept;
        return setParameters(target, parameters);
    }

    function addParameter(target: SweepInfo) {
        const free = details.parameters.find(
            (parameter) => !target.parameters.some((swept) => swept.parameter === parameter.name)
        );
        if (!free) return;
        const length = target.parameters[0] ? count(target.parameters[0].values) : 5;
        const kind = target.combine === 'together' ? 'list' : 'count';
        let swept = values(free.name, kind);
        if (kind === 'list') {
            const first = start(free.name);
            swept = {
                list: Array.from({ length }, (_, n) => formatNumber(first * (1 + n / length)))
            };
        }
        return setParameters(target, [
            ...target.parameters,
            { parameter: free.name, values: swept }
        ]);
    }

    /** How many values a parameter takes, as the editor counts them. */
    function count(swept: SweepValues): number {
        if ('list' in swept) return swept.list.length;
        if ('count' in swept) return swept.count;
        return Math.floor(((swept.to - swept.from) / swept.step) * (1 + 1e-12)) + 1;
    }

    async function remove(target: SweepInfo) {
        await run(async () => {
            await edits.sweeps.remove(store, target.id);
            await select(store.id, 'sweeps', null);
        });
    }

    const solver = $derived(
        sweep ? details.setups.find((s) => s.id === sweep.setup)?.setup.solver : undefined
    );
    const services = $derived(
        jobServices().filter(
            (service) =>
                service.connection.status === 'online' &&
                solver != null &&
                hostsSolver(service.url, solver)
        )
    );

    async function runPoints(target: SweepInfo, spread: boolean) {
        busy = true;
        error = null;
        try {
            const job = await runSweep(
                store.id,
                target.id,
                spread ? services.map((service) => service.url) : [],
                pointSplit === 'none' ? undefined : { by: pointSplit }
            );
            ui.bottomTab = 'jobs';
            await goto(`/projects/${store.id}/jobs?id=${job.id}`, { noScroll: true });
        } catch (failure) {
            error =
                failure instanceof RunRefused && failure.issues.length
                    ? failure.issues
                          .map(
                              (issue) =>
                                  `${describeTarget(issue.target, store.details)}: ${issue.message}`
                          )
                          .join('; ')
                    : errorMessage(failure);
        } finally {
            busy = false;
        }
    }

    const numberField = (value: number, commit: (value: number) => void) => ({
        value,
        onchange: (event: Event) => {
            const next = Number((event.currentTarget as HTMLInputElement).value);
            if (Number.isFinite(next)) commit(next);
        }
    });
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Sweeps"
        items={sweeps}
        selected={sweep?.id ?? null}
        select={(id) => select(store.id, 'sweeps', id)}
        {remove}
        {add}
        addLabel="New"
        empty="None yet: a sweep runs a setup once per value of some parameters.">
        {#snippet row(entry)}
            <div class="truncate">{entry.name}</div>
            <div class="text-muted truncate text-xs">{summary(entry)}</div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if sweep}
            {@const target = sweep}
            <div class="grid max-w-4xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Sweep name"
                            value={target.name}
                            commit={(name) =>
                                edits.sweeps.update(store, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label">Setup</span>
                        <select
                            class="control"
                            value={target.setup}
                            onchange={(event) =>
                                run(() =>
                                    edits.sweeps.update(store, target.id, {
                                        setup: Number(event.currentTarget.value)
                                    })
                                )}>
                            {#each details.setups as setup (setup.id)}
                                <option value={setup.id}>{setup.name}</option>
                            {/each}
                        </select>
                    </label>
                    <label class="flex flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Points
                            <Help title="Points">
                                <ul>
                                    <li>
                                        <b>Every combination:</b>
                                        every combination of the values, the first parameter changing
                                        slowest.
                                    </li>
                                    <li>
                                        <b>Values together:</b>
                                        point n takes each parameter’s n-th value: lists of one length.
                                    </li>
                                </ul>
                                <p>A point whose values make the model invalid fails alone.</p>
                            </Help>
                        </span>
                        <select
                            class="control"
                            value={target.combine ?? 'all'}
                            onchange={(event) =>
                                run(() =>
                                    edits.sweeps.update(store, target.id, {
                                        combine: event.currentTarget.value as Combine
                                    })
                                )}>
                            <option value="all">Every combination</option>
                            <option value="together">Values together</option>
                        </select>
                    </label>
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>

                <section class="grid gap-2">
                    <h3 class="eyebrow">Parameters</h3>
                    {#each target.parameters as swept, index (swept.parameter)}
                        {@const kind = mode(swept.values)}
                        {@const range = swept.values}
                        <div class="flex flex-wrap items-end gap-2">
                            <label class="flex flex-col gap-1">
                                <span class="label">Parameter</span>
                                <select
                                    class="control w-36"
                                    value={swept.parameter}
                                    onchange={(event) =>
                                        replace(target, index, {
                                            ...swept,
                                            parameter: event.currentTarget.value
                                        })}>
                                    {#each details.parameters as parameter (parameter.id)}
                                        <option value={parameter.name}>{parameter.name}</option>
                                    {/each}
                                </select>
                            </label>
                            <label class="flex flex-col gap-1">
                                <span class="label">Values</span>
                                <select
                                    class="control"
                                    value={kind}
                                    onchange={(event) =>
                                        replace(target, index, {
                                            ...swept,
                                            values: values(
                                                swept.parameter,
                                                event.currentTarget.value as Mode,
                                                swept.values
                                            )
                                        })}>
                                    {#each Object.entries(modes) as [value, label] (value)}
                                        <option {value}>{label}</option>
                                    {/each}
                                </select>
                            </label>
                            {#if 'list' in range}
                                <label class="flex min-w-48 flex-1 flex-col gap-1">
                                    <span class="label">Expressions, comma-separated</span>
                                    <input
                                        class="control font-mono"
                                        value={range.list.join(', ')}
                                        onchange={(event) =>
                                            replace(target, index, {
                                                ...swept,
                                                values: {
                                                    list: event.currentTarget.value
                                                        .split(',')
                                                        .map((value) => value.trim())
                                                        .filter((value) => value !== '')
                                                }
                                            })} />
                                </label>
                            {:else}
                                <label class="flex flex-col gap-1">
                                    <span class="label">From</span>
                                    <input
                                        class="control w-24"
                                        type="number"
                                        {...numberField(range.from, (from) =>
                                            replace(target, index, {
                                                ...swept,
                                                values: { ...range, from }
                                            })
                                        )} />
                                </label>
                                <label class="flex flex-col gap-1">
                                    <span class="label">To</span>
                                    <input
                                        class="control w-24"
                                        type="number"
                                        {...numberField(range.to, (to) =>
                                            replace(target, index, {
                                                ...swept,
                                                values: { ...range, to }
                                            })
                                        )} />
                                </label>
                                {#if 'count' in range}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Count</span>
                                        <input
                                            class="control w-20"
                                            type="number"
                                            min="1"
                                            step="1"
                                            {...numberField(range.count, (count) =>
                                                replace(target, index, {
                                                    ...swept,
                                                    values: { ...range, count: Math.round(count) }
                                                })
                                            )} />
                                    </label>
                                {:else}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Step</span>
                                        <input
                                            class="control w-24"
                                            type="number"
                                            {...numberField(range.step, (step) =>
                                                replace(target, index, {
                                                    ...swept,
                                                    values: { ...range, step }
                                                })
                                            )} />
                                    </label>
                                {/if}
                            {/if}
                            <span class="text-muted pb-1.5 text-xs">
                                {count(swept.values)} values
                            </span>
                            <button
                                type="button"
                                aria-label="Remove parameter"
                                class="text-danger hover:bg-danger-soft rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                disabled={target.parameters.length === 1}
                                title={target.parameters.length === 1
                                    ? 'A sweep sweeps at least one parameter'
                                    : undefined}
                                onclick={() =>
                                    setParameters(
                                        target,
                                        target.parameters.filter((_, at) => at !== index)
                                    )}>
                                <Icon icon={trash} class="size-4" />
                            </button>
                        </div>
                    {/each}
                    <div>
                        <button
                            type="button"
                            class="btn btn-sm text-accent"
                            disabled={target.parameters.length >= details.parameters.length}
                            onclick={() => addParameter(target)}>
                            Add a parameter
                        </button>
                    </div>
                </section>

                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                <section class="flex flex-wrap items-center gap-3">
                    <label class="flex items-center gap-2 text-xs">
                        <span class="text-muted">Points</span>
                        <select
                            class="control text-xs"
                            bind:value={pointSplit}
                            title="Split each point into parts on the workers, as a split job is">
                            <option value="none">run whole</option>
                            <option value="runs">split by runs</option>
                            <option value="band">split by band</option>
                        </select>
                    </label>
                    <button
                        type="button"
                        class="btn btn-primary"
                        disabled={busy || services.length === 0}
                        onclick={() => runPoints(target, false)}>
                        Run {target.points}
                        {target.points === 1 ? 'point' : 'points'}
                    </button>
                    {#if services.length > 1}
                        <button
                            type="button"
                            class="btn"
                            disabled={busy}
                            title="Runs the points on the workers of every connected job service that hosts the setup's solver"
                            onclick={() => runPoints(target, true)}>
                            Spread over {services.length} services
                        </button>
                    {/if}
                    {#if services.length === 0}
                        <span class="text-muted text-xs">
                            No connected job service runs the setup's solver.
                        </span>
                    {/if}
                </section>
            </div>
        {:else}
            <p class="text-muted p-5">
                Select a sweep, or create one: it runs a setup once per point, each point some
                parameters given other values, and keeps every point's results.
            </p>
        {/if}
    </div>
</div>
