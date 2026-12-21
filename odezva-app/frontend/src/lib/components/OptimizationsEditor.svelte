<script lang="ts">
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import { goto } from '$app/navigation';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        Algorithm,
        Drive,
        Goal,
        Measure,
        Operator,
        OptimizationInfo,
        Number as GoalNumber,
        OptimizedParameter
    } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { RunRefused, runOptimization } from '$lib/state/jobs.svelte';
    import { jobServices } from '$lib/state/jobServices.svelte';
    import { hostsSolver, solverById } from '$lib/state/solvers.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import { describeTarget } from '$lib/issues';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { constant } from '$lib/geometry';
    import { frequencyUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import TextCell from './TextCell.svelte';
    import MaskGrid from './MaskGrid.svelte';
    import RawCopy from './RawCopy.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const optimizations = $derived(details.optimizations);
    const optimization = $derived(optimizations.find((entry) => entry.id === selectedId()) ?? null);
    const frequencyUnit = $derived(frequencyUnits[details.units.frequency]);
    let error = $state<string | null>(null);
    let busy = $state(false);

    const algorithms: Record<Algorithm, string> = {
        nelder_mead: 'Nelder–Mead',
        cma_es: 'CMA-ES',
        genetic: 'Genetic (for masks)'
    };
    const drives: Record<Drive, string> = {
        auto: 'Automatic',
        assisted: 'Assisted: approve each batch',
        external: 'External: a script chooses the points'
    };
    const operators: Record<Operator, string> = {
        below: 'below',
        above: 'above',
        equal: 'equal to',
        minimize: 'minimize',
        maximize: 'maximize'
    };
    const measureKinds: Record<Measure['type'], string> = {
        network: 'Network parameter',
        far_field: 'Far-field pattern',
        resonance: 'Resonance',
        told: 'Told by a script'
    };
    const parts = {
        db: 'dB',
        magnitude: 'magnitude',
        phase: 'phase (°)',
        real: 'real part',
        imaginary: 'imaginary part',
        accepted: 'power accepted (1 − |x|²)'
    } as const;
    const patterns = {
        directivity: 'directivity',
        gain: 'gain',
        realized_gain: 'realized gain'
    } as const;
    const signalOutputs = ['field_probe', 'voltage', 'current', 'port_signals'];

    const outputsOf = (types: string[]) =>
        details.outputs.filter((output) => types.includes(output.kind.type));

    /** A parameter's own value, to center its bounds on. */
    function value(name: string): number {
        const parameter = details.parameters.find((entry) => entry.name === name);
        return (parameter && constant(parameter.value)) ?? 1;
    }

    function bounds(name: string): OptimizedParameter {
        const middle = value(name);
        const spread = Math.abs(middle) / 2 || 1;
        return { parameter: name, min: middle - spread, max: middle + spread, start: middle };
    }

    function summary(entry: OptimizationInfo): string {
        const names = [
            ...(entry.parameters ?? []).map((varied) => varied.parameter),
            ...(entry.masks ?? []).map((varied) => varied.mask)
        ].join(', ');
        const goals = entry.goals?.length ?? 0;
        return `${names} · ${goals} ${goals === 1 ? 'goal' : 'goals'} · ${algorithms[entry.algorithm ?? 'nelder_mead']}`;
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
            const mask = details.masks[0];
            if (!setup || !(parameter || mask)) {
                throw new Error(
                    'An optimization needs a setup to run and a parameter or mask to vary.'
                );
            }
            const created = await edits.optimizations.create(store, {
                name: freshName('optimization', optimizations),
                setup: setup.id,
                ...(parameter
                    ? { parameters: [bounds(parameter.name)] }
                    : { parameters: [], masks: [{ mask: mask.name }], algorithm: 'genetic' }),
                goals: []
            });
            await select(store.id, 'optimizations', created);
        });

    const update = (
        target: OptimizationInfo,
        patch: Parameters<typeof edits.optimizations.update>[2]
    ) => run(() => edits.optimizations.update(store, target.id, patch));

    function setParameter(target: OptimizationInfo, index: number, varied: OptimizedParameter) {
        const parameters = (target.parameters ?? []).slice();
        parameters[index] = varied;
        return update(target, { parameters });
    }

    function addParameter(target: OptimizationInfo) {
        const free = details.parameters.find(
            (parameter) =>
                !(target.parameters ?? []).some((varied) => varied.parameter === parameter.name)
        );
        if (free)
            return update(target, {
                parameters: [...(target.parameters ?? []), bounds(free.name)]
            });
    }

    /** The coordinates a search moves: each parameter and each free cell of a mask. */
    const dimension = (target: OptimizationInfo) =>
        (target.parameters ?? []).length +
        (target.masks ?? []).reduce(
            (sum, varied) =>
                sum + (details.masks.find((mask) => mask.name === varied.mask)?.free ?? 0),
            0
        );

    /** The points the search's first batch asks for, as the job service counts them. */
    const firstBatch = (target: OptimizationInfo) => {
        const n = dimension(target);
        const cma = 4 + Math.floor(3 * Math.log(Math.max(n, 1)));
        if (target.algorithm === 'nelder_mead') return n + 1;
        if (target.algorithm === 'genetic') return Math.max(4, target.batch ?? 2 * cma);
        return Math.max(2, target.batch ?? cma);
    };

    function addMask(target: OptimizationInfo) {
        const free = details.masks.find(
            (mask) => !(target.masks ?? []).some((varied) => varied.mask === mask.name)
        );
        if (free) return update(target, { masks: [...(target.masks ?? []), { mask: free.name }] });
    }

    /** Whether the solver of `target`'s setup can keep a mesh fixed. */
    const keepsMesh = (target: OptimizationInfo) =>
        solverById(
            store.details?.setups.find((setup) => setup.id === target.setup)?.setup.solver ?? ''
        )?.capabilities.fixed_mesh ?? false;

    function setGoal(target: OptimizationInfo, index: number, goal: Goal) {
        const goals = (target.goals ?? []).slice();
        goals[index] = goal;
        return update(target, { goals });
    }

    /** A fresh measure of `kind`, keeping the band. */
    function measure(
        kind: Measure['type'],
        band?: { start: GoalNumber; end: GoalNumber } | null
    ): Measure {
        switch (kind) {
            case 'network':
                return { type: 'network', row: 0, column: 0, part: 'db', band };
            case 'far_field': {
                const output = outputsOf(['far_field'])[0];
                return { type: 'far_field', output: output?.id ?? 0, theta: 0, phi: 0, band };
            }
            case 'resonance': {
                const output = outputsOf(signalOutputs)[0];
                return { type: 'resonance', output: output?.id ?? 0, band };
            }
            case 'told':
                return { type: 'told', name: 'cost' };
        }
    }

    function addGoal(target: OptimizationInfo) {
        const { start, end } = details.frequencies_of_interest;
        const band = { start: constant(start.value) ?? 0, end: constant(end.value) ?? 1 };
        const goal: Goal = { measure: measure('network', band), operator: 'below', target: -10 };
        return update(target, { goals: [...(target.goals ?? []), goal] });
    }

    /** The optimization as the API takes it: without its id. */
    function raw(target: OptimizationInfo) {
        const body: Partial<OptimizationInfo> = { ...target };
        delete body.id;
        return body as Omit<OptimizationInfo, 'id'>;
    }

    const duplicate = (target: OptimizationInfo) =>
        run(async () => {
            const created = await edits.optimizations.create(store, {
                ...raw(target),
                name: optimizations.some((entry) => entry.name === `${target.name} copy`)
                    ? freshName(`${target.name} copy`, optimizations)
                    : `${target.name} copy`
            });
            await select(store.id, 'optimizations', created);
        });

    /** Replaces everything but the name with a pasted optimization. */
    function pasteWhole(target: OptimizationInfo, value: unknown) {
        if (typeof value !== 'object' || value === null || Array.isArray(value)) {
            throw new Error('Not an optimization: expected a JSON object.');
        }
        const body = { ...value } as Partial<OptimizationInfo>;
        delete body.id;
        delete body.name;
        return edits.optimizations.update(store, target.id, {
            verify: null,
            batch: null,
            ...body
        });
    }

    function pasteList(target: OptimizationInfo, key: 'parameters' | 'goals', value: unknown) {
        if (!Array.isArray(value)) throw new Error(`Not a list of ${key}: expected a JSON array.`);
        return edits.optimizations.update(store, target.id, { [key]: value });
    }

    async function remove(target: OptimizationInfo) {
        await run(async () => {
            await edits.optimizations.remove(store, target.id);
            await select(store.id, 'optimizations', null);
        });
    }

    const solver = $derived(
        optimization
            ? details.setups.find((s) => s.id === optimization.setup)?.setup.solver
            : undefined
    );
    const services = $derived(
        jobServices().filter(
            (service) =>
                service.connection.status === 'online' &&
                solver != null &&
                hostsSolver(service.url, solver)
        )
    );

    async function start(target: OptimizationInfo, spread: boolean) {
        busy = true;
        error = null;
        try {
            const job = await runOptimization(
                store.id,
                target.id,
                spread ? services.map((service) => service.url) : []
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

    /**
     * A text input taking a number or an expression of the parameters, evaluated at each
     * point with its values; empty commits null.
     */
    const goalNumberField = (
        value: GoalNumber | null | undefined,
        commit: (value: GoalNumber | null) => void
    ) => ({
        value: value ?? '',
        title: 'A number, or an expression of the parameters, evaluated at each point with its values',
        onchange: (event: Event) => {
            const text = (event.currentTarget as HTMLInputElement).value.trim();
            if (text === '') return commit(null);
            const next = Number(text);
            commit(Number.isFinite(next) ? next : text);
        }
    });

    /** The smaller of two band ends, when both are numbers; else the first. */
    const lower = (a: GoalNumber, b: GoalNumber) =>
        typeof a === 'number' && typeof b === 'number' ? Math.min(a, b) : a;
    const upper = (a: GoalNumber, b: GoalNumber) =>
        typeof a === 'number' && typeof b === 'number' ? Math.max(a, b) : a;

    /** A number input that commits finite values; empty commits `empty`. */
    const numberField = (
        value: number | null | undefined,
        commit: (value: number | null) => void,
        empty?: null
    ) => ({
        value: value ?? '',
        onchange: (event: Event) => {
            const text = (event.currentTarget as HTMLInputElement).value.trim();
            if (text === '' && empty === null) return commit(null);
            const next = Number(text);
            if (text !== '' && Number.isFinite(next)) commit(next);
        }
    });
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Optimizations"
        items={optimizations}
        selected={optimization?.id ?? null}
        select={(id) => select(store.id, 'optimizations', id)}
        {add}
        addLabel="New"
        empty="None yet: an optimization searches parameters' values for the best goals.">
        {#snippet row(entry)}
            <div class="truncate">{entry.name}</div>
            <div class="text-muted truncate text-xs">{summary(entry)}</div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if optimization}
            {@const target = optimization}
            {@const goals = target.goals ?? []}
            <div class="grid max-w-5xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Optimization name"
                            value={target.name}
                            commit={(name) =>
                                edits.optimizations.update(store, target.id, {
                                    name: name.trim()
                                })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label">Setup</span>
                        <select
                            class="control"
                            value={target.setup}
                            onchange={(event) =>
                                update(target, { setup: Number(event.currentTarget.value) })}>
                            {#each details.setups as setup (setup.id)}
                                <option value={setup.id}>{setup.name}</option>
                            {/each}
                        </select>
                    </label>
                    <button type="button" class="btn" onclick={() => duplicate(target)}>
                        Duplicate
                    </button>
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                <div class="grid gap-1">
                    <RawCopy
                        label="optimization"
                        value={raw(target)}
                        paste={(value) => pasteWhole(target, value)} />
                </div>

                <section class="grid gap-2">
                    <div class="flex flex-wrap items-center justify-between gap-2">
                        <h3 class="eyebrow">Parameters</h3>
                        <RawCopy
                            label="parameters"
                            value={target.parameters ?? []}
                            paste={(value) => pasteList(target, 'parameters', value)} />
                    </div>
                    <p class="text-muted text-xs">
                        Each varies between its bounds, from its start (by default their middle).
                    </p>
                    {#each target.parameters ?? [] as varied, index (varied.parameter)}
                        <div class="flex flex-wrap items-end gap-2">
                            <label class="flex flex-col gap-1">
                                <span class="label">Parameter</span>
                                <select
                                    class="control w-36"
                                    value={varied.parameter}
                                    onchange={(event) =>
                                        setParameter(target, index, {
                                            ...varied,
                                            parameter: event.currentTarget.value
                                        })}>
                                    {#each details.parameters as parameter (parameter.id)}
                                        <option value={parameter.name}>{parameter.name}</option>
                                    {/each}
                                </select>
                            </label>
                            <label class="flex flex-col gap-1">
                                <span class="label">Min</span>
                                <input
                                    class="control w-24"
                                    type="number"
                                    {...numberField(varied.min, (min) =>
                                        setParameter(target, index, { ...varied, min: min! })
                                    )} />
                            </label>
                            <label class="flex flex-col gap-1">
                                <span class="label">Max</span>
                                <input
                                    class="control w-24"
                                    type="number"
                                    {...numberField(varied.max, (max) =>
                                        setParameter(target, index, { ...varied, max: max! })
                                    )} />
                            </label>
                            <label class="flex flex-col gap-1">
                                <span class="label">Start</span>
                                <input
                                    class="control w-24"
                                    type="number"
                                    placeholder="middle"
                                    {...numberField(
                                        varied.start,
                                        (start) =>
                                            setParameter(target, index, { ...varied, start }),
                                        null
                                    )} />
                            </label>
                            <button
                                type="button"
                                aria-label="Remove parameter"
                                class="text-danger hover:bg-danger-soft rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                disabled={(target.parameters ?? []).length +
                                    (target.masks ?? []).length ===
                                    1}
                                title={(target.parameters ?? []).length +
                                    (target.masks ?? []).length ===
                                1
                                    ? 'An optimization varies at least one parameter or mask'
                                    : undefined}
                                onclick={() =>
                                    update(target, {
                                        parameters: (target.parameters ?? []).filter(
                                            (_, at) => at !== index
                                        )
                                    })}>
                                <Icon icon={trash} class="size-4" />
                            </button>
                        </div>
                    {/each}
                    <div>
                        <button
                            type="button"
                            class="btn btn-sm text-accent"
                            disabled={(target.parameters ?? []).length >= details.parameters.length}
                            onclick={() => addParameter(target)}>
                            Add a parameter
                        </button>
                    </div>
                </section>

                {#if details.masks.length}
                    <section class="grid gap-2">
                        <h3 class="eyebrow">Masks</h3>
                        <p class="text-muted text-xs">
                            Each varies every free cell, from its value in the project; the best
                            point's mask applies as a parameter's value does.
                            {#if (target.masks ?? []).length && target.algorithm !== 'genetic'}
                                <span class="text-warn">
                                    {algorithms[target.algorithm ?? 'nelder_mead']} moves numbers and
                                    rounds cells to states; the genetic algorithm suits masks.
                                </span>
                            {/if}
                        </p>
                        {#each target.masks ?? [] as varied, index (varied.mask)}
                            {@const mask = details.masks.find(
                                (entry) => entry.name === varied.mask
                            )}
                            <div class="flex flex-wrap items-center gap-2">
                                <select
                                    class="control w-36"
                                    aria-label="Mask"
                                    value={varied.mask}
                                    onchange={(event) =>
                                        update(target, {
                                            masks: (target.masks ?? []).map((other, at) =>
                                                at === index
                                                    ? { mask: event.currentTarget.value }
                                                    : other
                                            )
                                        })}>
                                    {#each details.masks as option (option.id)}
                                        <option value={option.name}>{option.name}</option>
                                    {/each}
                                </select>
                                {#if mask}
                                    <MaskGrid
                                        size={mask.size}
                                        states={mask.states}
                                        levels={mask.levels ?? 2}
                                        freeCell={mask.free_cell}
                                        cell={6} />
                                    <span class="text-muted text-xs">
                                        {mask.free} free cells · {mask.levels ?? 2} levels
                                    </span>
                                {/if}
                                <button
                                    type="button"
                                    aria-label="Remove mask"
                                    class="text-danger hover:bg-danger-soft rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                    disabled={(target.parameters ?? []).length +
                                        (target.masks ?? []).length ===
                                        1}
                                    onclick={() =>
                                        update(target, {
                                            masks: (target.masks ?? []).filter(
                                                (_, at) => at !== index
                                            )
                                        })}>
                                    <Icon icon={trash} class="size-4" />
                                </button>
                            </div>
                        {/each}
                        <div>
                            <button
                                type="button"
                                class="btn btn-sm text-accent"
                                disabled={(target.masks ?? []).length >= details.masks.length}
                                onclick={() => addMask(target)}>
                                Add a mask
                            </button>
                        </div>
                    </section>
                {/if}

                <section class="grid gap-2">
                    <div class="flex flex-wrap items-center justify-between gap-2">
                        <h3 class="eyebrow">Goals</h3>
                        <RawCopy
                            label="goals"
                            value={goals}
                            paste={(value) => pasteList(target, 'goals', value)} />
                    </div>
                    <p class="text-muted text-xs">
                        A point's cost adds up each goal's weighted squared miss over its band ({frequencyUnit});
                        the search lowers it. With no goals, a script tells each point's cost.
                    </p>
                    {#each goals as goal, index (index)}
                        {@const m = goal.measure}
                        <div class="border-line grid gap-2 rounded border p-3">
                            <div class="flex flex-wrap items-end gap-2">
                                <label class="flex flex-col gap-1">
                                    <span class="label">Measure</span>
                                    <select
                                        class="control"
                                        value={m.type}
                                        onchange={(event) =>
                                            setGoal(target, index, {
                                                ...goal,
                                                measure: measure(
                                                    event.currentTarget.value as Measure['type'],
                                                    'band' in m ? m.band : null
                                                )
                                            })}>
                                        {#each Object.entries(measureKinds) as [value, label] (value)}
                                            <option {value}>{label}</option>
                                        {/each}
                                    </select>
                                </label>
                                {#if m.type === 'network'}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Matrix</span>
                                        <select
                                            class="control"
                                            value={m.parameters ?? 's'}
                                            onchange={(event) =>
                                                setGoal(target, index, {
                                                    ...goal,
                                                    measure: {
                                                        ...m,
                                                        parameters: event.currentTarget.value as
                                                            | 's'
                                                            | 'z'
                                                            | 'y'
                                                    }
                                                })}>
                                            <option value="s">S</option>
                                            <option value="z">Z</option>
                                            <option value="y">Y</option>
                                        </select>
                                    </label>
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Row, column</span>
                                        <span class="flex gap-1">
                                            <input
                                                class="control w-14"
                                                type="number"
                                                min="1"
                                                aria-label="Row"
                                                {...numberField(m.row + 1, (row) =>
                                                    setGoal(target, index, {
                                                        ...goal,
                                                        measure: {
                                                            ...m,
                                                            row: Math.max(0, row! - 1)
                                                        }
                                                    })
                                                )} />
                                            <input
                                                class="control w-14"
                                                type="number"
                                                min="1"
                                                aria-label="Column"
                                                {...numberField(m.column + 1, (column) =>
                                                    setGoal(target, index, {
                                                        ...goal,
                                                        measure: {
                                                            ...m,
                                                            column: Math.max(0, column! - 1)
                                                        }
                                                    })
                                                )} />
                                        </span>
                                    </label>
                                    <label class="flex flex-col gap-1">
                                        <span class="label">As</span>
                                        <select
                                            class="control"
                                            value={m.distance_from ? 'distance' : (m.part ?? 'db')}
                                            onchange={(event) => {
                                                const choice = event.currentTarget.value;
                                                setGoal(target, index, {
                                                    ...goal,
                                                    measure:
                                                        choice === 'distance'
                                                            ? {
                                                                  ...m,
                                                                  distance_from: { re: 50, im: 0 }
                                                              }
                                                            : {
                                                                  ...m,
                                                                  distance_from: null,
                                                                  part: choice as keyof typeof parts
                                                              }
                                                });
                                            }}>
                                            {#each Object.entries(parts) as [value, label] (value)}
                                                <option {value}>{label}</option>
                                            {/each}
                                            <option value="distance">distance from a value</option>
                                        </select>
                                    </label>
                                    {#if m.distance_from}
                                        {@const from = m.distance_from}
                                        <label class="flex flex-col gap-1">
                                            <span class="label">Re, Im</span>
                                            <span class="flex gap-1">
                                                <input
                                                    class="control w-20"
                                                    type="number"
                                                    aria-label="Real part"
                                                    {...numberField(from.re, (re) =>
                                                        setGoal(target, index, {
                                                            ...goal,
                                                            measure: {
                                                                ...m,
                                                                distance_from: { ...from, re: re! }
                                                            }
                                                        })
                                                    )} />
                                                <input
                                                    class="control w-20"
                                                    type="number"
                                                    aria-label="Imaginary part"
                                                    {...numberField(from.im, (im) =>
                                                        setGoal(target, index, {
                                                            ...goal,
                                                            measure: {
                                                                ...m,
                                                                distance_from: { ...from, im: im! }
                                                            }
                                                        })
                                                    )} />
                                            </span>
                                        </label>
                                    {/if}
                                    {#if (m.parameters ?? 's') === 's'}
                                        {@const load =
                                            m.load_impedances?.[0] ??
                                            (m.reference_impedances?.[0] != null
                                                ? { re: m.reference_impedances[0], im: 0 }
                                                : null)}
                                        <label
                                            class="flex flex-col gap-1"
                                            title="Refers S, as power waves, to this impedance on every terminal rather than the ports' own: a chip's, say, so that |S11| is zero at the conjugate match">
                                            <span class="label">Referred to (Ω): Re, Im</span>
                                            <span class="flex gap-1">
                                                <input
                                                    class="control w-20"
                                                    type="number"
                                                    aria-label="Reference resistance"
                                                    placeholder="ports'"
                                                    {...numberField(
                                                        load?.re,
                                                        (re) =>
                                                            setGoal(target, index, {
                                                                ...goal,
                                                                measure: {
                                                                    ...m,
                                                                    reference_impedances: null,
                                                                    load_impedances:
                                                                        re == null
                                                                            ? null
                                                                            : [
                                                                                  {
                                                                                      re,
                                                                                      im:
                                                                                          load?.im ??
                                                                                          0
                                                                                  }
                                                                              ]
                                                                }
                                                            }),
                                                        null
                                                    )} />
                                                <input
                                                    class="control w-20"
                                                    type="number"
                                                    aria-label="Reference reactance"
                                                    placeholder="0"
                                                    disabled={load == null}
                                                    {...numberField(load?.im ?? null, (im) =>
                                                        setGoal(target, index, {
                                                            ...goal,
                                                            measure: {
                                                                ...m,
                                                                reference_impedances: null,
                                                                load_impedances: [
                                                                    { re: load!.re, im: im ?? 0 }
                                                                ]
                                                            }
                                                        })
                                                    )} />
                                            </span>
                                        </label>
                                    {/if}
                                {:else if m.type === 'far_field' || m.type === 'resonance'}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Output</span>
                                        <select
                                            class="control w-36"
                                            value={m.output}
                                            onchange={(event) =>
                                                setGoal(target, index, {
                                                    ...goal,
                                                    measure: {
                                                        ...m,
                                                        output: Number(event.currentTarget.value)
                                                    }
                                                })}>
                                            {#each outputsOf(m.type === 'far_field' ? ['far_field'] : signalOutputs) as output (output.id)}
                                                <option value={output.id}>{output.name}</option>
                                            {/each}
                                        </select>
                                    </label>
                                    {#if m.type === 'far_field'}
                                        <label class="flex flex-col gap-1">
                                            <span class="label">θ, φ (°)</span>
                                            <span class="flex gap-1">
                                                <input
                                                    class="control w-16"
                                                    type="number"
                                                    aria-label="Theta"
                                                    {...numberField(m.theta, (theta) =>
                                                        setGoal(target, index, {
                                                            ...goal,
                                                            measure: { ...m, theta: theta! }
                                                        })
                                                    )} />
                                                <input
                                                    class="control w-16"
                                                    type="number"
                                                    aria-label="Phi"
                                                    {...numberField(m.phi, (phi) =>
                                                        setGoal(target, index, {
                                                            ...goal,
                                                            measure: { ...m, phi: phi! }
                                                        })
                                                    )} />
                                            </span>
                                        </label>
                                        <label class="flex flex-col gap-1">
                                            <span class="label">Pattern (dBi)</span>
                                            <select
                                                class="control"
                                                value={m.quantity ?? 'directivity'}
                                                onchange={(event) =>
                                                    setGoal(target, index, {
                                                        ...goal,
                                                        measure: {
                                                            ...m,
                                                            quantity: event.currentTarget
                                                                .value as keyof typeof patterns
                                                        }
                                                    })}>
                                                {#each Object.entries(patterns) as [value, label] (value)}
                                                    <option {value}>{label}</option>
                                                {/each}
                                            </select>
                                        </label>
                                    {:else}
                                        <label class="flex flex-col gap-1">
                                            <span class="label">Of the strongest</span>
                                            <select
                                                class="control"
                                                value={m.quantity ?? 'frequency'}
                                                onchange={(event) =>
                                                    setGoal(target, index, {
                                                        ...goal,
                                                        measure: {
                                                            ...m,
                                                            quantity: event.currentTarget.value as
                                                                | 'frequency'
                                                                | 'q'
                                                        }
                                                    })}>
                                                <option value="frequency">
                                                    frequency ({frequencyUnit})
                                                </option>
                                                <option value="q">Q</option>
                                            </select>
                                        </label>
                                    {/if}
                                {:else}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Name</span>
                                        <input
                                            class="control w-36 font-mono"
                                            value={m.name}
                                            onchange={(event) =>
                                                setGoal(target, index, {
                                                    ...goal,
                                                    measure: {
                                                        ...m,
                                                        name: event.currentTarget.value.trim()
                                                    }
                                                })} />
                                    </label>
                                {/if}
                            </div>
                            <div class="flex flex-wrap items-end gap-2">
                                {#if m.type !== 'told'}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Band ({frequencyUnit})</span>
                                        <span class="flex gap-1">
                                            <input
                                                class="control w-24"
                                                aria-label="Band start"
                                                placeholder="all"
                                                {...goalNumberField(m.band?.start, (start) =>
                                                    setGoal(target, index, {
                                                        ...goal,
                                                        measure: {
                                                            ...m,
                                                            band:
                                                                start == null
                                                                    ? null
                                                                    : {
                                                                          start,
                                                                          end: upper(
                                                                              m.band?.end ?? start,
                                                                              start
                                                                          )
                                                                      }
                                                        }
                                                    })
                                                )} />
                                            <input
                                                class="control w-24"
                                                aria-label="Band end"
                                                placeholder="all"
                                                {...goalNumberField(m.band?.end, (end) =>
                                                    setGoal(target, index, {
                                                        ...goal,
                                                        measure: {
                                                            ...m,
                                                            band:
                                                                end == null
                                                                    ? null
                                                                    : {
                                                                          start: lower(
                                                                              m.band?.start ?? end,
                                                                              end
                                                                          ),
                                                                          end
                                                                      }
                                                        }
                                                    })
                                                )} />
                                        </span>
                                    </label>
                                {/if}
                                <label class="flex flex-col gap-1">
                                    <span class="label">Hold it</span>
                                    <select
                                        class="control"
                                        value={goal.operator}
                                        onchange={(event) =>
                                            setGoal(target, index, {
                                                ...goal,
                                                operator: event.currentTarget.value as Operator
                                            })}>
                                        {#each Object.entries(operators) as [value, label] (value)}
                                            <option {value}>{label}</option>
                                        {/each}
                                    </select>
                                </label>
                                {#if goal.operator !== 'minimize' && goal.operator !== 'maximize'}
                                    <label class="flex flex-col gap-1">
                                        <span class="label">Target</span>
                                        <input
                                            class="control w-28"
                                            {...goalNumberField(goal.target ?? 0, (value) =>
                                                setGoal(target, index, {
                                                    ...goal,
                                                    target: value ?? 0
                                                })
                                            )} />
                                    </label>
                                {/if}
                                <label class="flex flex-col gap-1">
                                    <span class="label">Weight</span>
                                    <input
                                        class="control w-20"
                                        type="number"
                                        min="0"
                                        {...numberField(goal.weight ?? 1, (weight) =>
                                            setGoal(target, index, { ...goal, weight: weight! })
                                        )} />
                                </label>
                                <button
                                    type="button"
                                    aria-label="Remove goal"
                                    title="Remove goal"
                                    class="text-danger hover:bg-danger-soft rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                    onclick={() =>
                                        update(target, {
                                            goals: goals.filter((_, at) => at !== index)
                                        })}>
                                    <Icon icon={trash} class="size-4" />
                                </button>
                            </div>
                        </div>
                    {/each}
                    <div>
                        <button
                            type="button"
                            class="btn btn-sm text-accent"
                            onclick={() => addGoal(target)}>
                            Add a goal
                        </button>
                    </div>
                </section>

                <section class="grid gap-2">
                    <h3 class="eyebrow">Search</h3>
                    <div class="flex flex-wrap items-end gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="label">Points chosen</span>
                            <select
                                class="control"
                                value={target.drive ?? 'auto'}
                                onchange={(event) =>
                                    update(target, { drive: event.currentTarget.value as Drive })}>
                                {#each Object.entries(drives) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        {#if (target.drive ?? 'auto') !== 'external'}
                            <label class="flex flex-col gap-1">
                                <span class="label">Algorithm</span>
                                <select
                                    class="control"
                                    value={target.algorithm ?? 'nelder_mead'}
                                    onchange={(event) =>
                                        update(target, {
                                            algorithm: event.currentTarget.value as Algorithm
                                        })}>
                                    {#each Object.entries(algorithms) as [value, label] (value)}
                                        <option {value}>{label}</option>
                                    {/each}
                                </select>
                            </label>
                            {#if target.algorithm === 'cma_es' || target.algorithm === 'genetic'}
                                <label
                                    class="flex flex-col gap-1"
                                    title="Points run side by side each generation">
                                    <span class="label">Population</span>
                                    <input
                                        class="control w-20"
                                        type="number"
                                        min="2"
                                        placeholder="auto"
                                        {...numberField(
                                            target.batch,
                                            (batch) =>
                                                update(target, {
                                                    batch: batch == null ? null : Math.round(batch)
                                                }),
                                            null
                                        )} />
                                </label>
                            {/if}
                            <label
                                class="flex flex-col gap-1"
                                title="It stops once its search has shrunk below this fraction of the bounds">
                                <span class="label">Tolerance</span>
                                <input
                                    class="control w-24"
                                    type="number"
                                    min="0"
                                    step="any"
                                    {...numberField(target.tolerance ?? 1e-3, (tolerance) =>
                                        update(target, { tolerance: tolerance! })
                                    )} />
                            </label>
                        {/if}
                        <label class="flex flex-col gap-1">
                            <span class="label">Budget (points)</span>
                            <input
                                class="control w-24"
                                type="number"
                                min="1"
                                {...numberField(target.budget ?? 100, (budget) =>
                                    update(target, { budget: Math.round(budget!) })
                                )} />
                        </label>
                    </div>
                    {#if target.drive !== 'external' && (target.budget ?? 100) < firstBatch(target)}
                        <p class="text-warn text-xs">
                            The search's first batch takes {firstBatch(target)} points: a budget below
                            that cannot run.
                        </p>
                    {/if}
                </section>

                <section class="grid gap-2">
                    <h3 class="eyebrow">Verify</h3>
                    <p class="text-muted text-xs">
                        A coarse mesh flatters some points more than others, and a search goes where
                        it flatters most. Name a setup to trust, such as a finer mesh: each batch's
                        best points run there too, their fine − coarse difference corrects the
                        points after them, and only verified points can be the best. Not counted in
                        the budget.
                    </p>
                    <div class="flex flex-wrap items-end gap-3">
                        <label class="flex min-w-0 flex-col gap-1">
                            <span class="label">Verify on</span>
                            <select
                                class="control"
                                value={target.verify?.setup ?? ''}
                                onchange={(event) => {
                                    const value = event.currentTarget.value;
                                    update(target, {
                                        verify:
                                            value === ''
                                                ? null
                                                : {
                                                      setup: Number(value),
                                                      count: target.verify?.count ?? 1
                                                  }
                                    });
                                }}>
                                <option value="">Nothing: trust the setup</option>
                                {#each details.setups.filter((s) => s.id !== target.setup) as setup (setup.id)}
                                    <option value={setup.id}>{setup.name}</option>
                                {/each}
                            </select>
                        </label>
                        {#if target.verify}
                            {@const verify = target.verify}
                            <label
                                class="flex flex-col gap-1"
                                title="The best points of each batch it verifies, if they beat the best verified">
                                <span class="label">Points per batch</span>
                                <input
                                    class="control w-24"
                                    type="number"
                                    min="1"
                                    {...numberField(verify.count ?? 1, (count) =>
                                        update(target, {
                                            verify: { ...verify, count: Math.round(count!) }
                                        })
                                    )} />
                            </label>
                        {/if}
                    </div>
                    {#if keepsMesh(target) || target.fixed_mesh}
                        <label
                            class="flex items-start gap-2 text-sm"
                            title="Mesh every point through the start point's mesh lines">
                            <input
                                type="checkbox"
                                class="mt-1 accent-(--c-accent)"
                                checked={target.fixed_mesh ?? false}
                                onchange={(event) =>
                                    update(target, { fixed_mesh: event.currentTarget.checked })} />
                            <span>
                                Keep the start point's mesh
                                <span class="text-muted block text-xs">
                                    Every point is meshed through the start's lines, with only those
                                    what it moves needs added, so points differ by their geometry
                                    rather than by a new mesh: the search sees smoother costs.
                                    Verify runs mesh as usual.
                                </span>
                            </span>
                        </label>
                    {/if}
                </section>

                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                <section class="flex flex-wrap items-center gap-3">
                    <button
                        type="button"
                        class="btn btn-primary"
                        disabled={busy || services.length === 0}
                        onclick={() => start(target, false)}>
                        Run the optimization
                    </button>
                    {#if services.length > 1}
                        <button
                            type="button"
                            class="btn"
                            disabled={busy}
                            title="Runs the points on the workers of every connected job service that hosts the setup's solver"
                            onclick={() => start(target, true)}>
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
                Select an optimization, or create one: it runs a setup at points its algorithm
                chooses within some parameters' bounds, scores each by its goals, and keeps the
                best.
            </p>
        {/if}
    </div>
</div>
