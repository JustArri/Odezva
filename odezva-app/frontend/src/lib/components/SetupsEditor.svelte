<script lang="ts">
    import { solverById, solverName, solvers, solversLoaded } from '$lib/state/solvers.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { ModelIssue, SetupInfo, SolverSetupString } from '$lib/generated/editor/models';
    import type { SettingSpec } from '$lib/generated/runtime/models';
    import { checkSetup } from '$lib/state/jobs.svelte';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import {
        applies,
        carryOver,
        checkValue,
        chosen,
        defaultSource,
        describeDefault,
        grouped,
        settingUnit
    } from '$lib/settings';
    import EntityList from './EntityList.svelte';
    import RunButton from './RunButton.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const setups = $derived(details.setups);
    const setup = $derived(setups.find((entry) => entry.id === selectedId()) ?? null);
    const runner = $derived(setup ? solverById(setup.setup.solver) : undefined);
    let error = $state<string | null>(null);

    function summary(entry: SetupInfo): string {
        const count = entry.setup.excitations?.length;
        const runs =
            count == null
                ? 'all excitations'
                : `${count} ${count === 1 ? 'excitation' : 'excitations'}`;
        return `${solverName(entry.setup.solver)} · ${runs}`;
    }

    const editorIssues = $derived(
        setup
            ? (store.model?.setup_issues.find((entry) => entry.setup === setup.id)?.issues ?? [])
            : []
    );

    // What the solver would reject, checked by the job service after each
    // change; `null` while unknown.
    let solverIssues = $state<ModelIssue[] | null>(null);
    $effect(() => {
        const id = setup?.id;
        void JSON.stringify(setup?.setup);
        void store.model?.revision;
        void runner;
        solverIssues = null;
        if (id == null || !runner) return;
        let stale = false;
        const timer = setTimeout(async () => {
            try {
                const issues = await checkSetup(store.id, id);
                if (!stale) solverIssues = issues;
            } catch {
                if (!stale) solverIssues = null;
            }
        }, 300);
        return () => {
            stale = true;
            clearTimeout(timer);
        };
    });

    const issues = $derived([
        ...editorIssues,
        ...(solverIssues ?? []).filter(
            (issue) =>
                !editorIssues.some(
                    (other) => other.field === issue.field && other.message === issue.message
                )
        )
    ]);

    /** The issue shown under a setting's input. */
    function fieldIssue(spec: SettingSpec, target: SetupInfo): string | null {
        const value = target.setup.settings?.[spec.key];
        if (value && 'value' in value) {
            const local = checkValue(spec, value.value, details.units);
            if (local) return `${spec.label} ${local}`;
        }
        return issues.find((issue) => issue.field === `settings.${spec.key}`)?.message ?? null;
    }

    /** Issues not shown under an input. */
    const listed = $derived(
        issues.filter(
            (issue) =>
                !runner?.settings.some(
                    (spec) =>
                        issue.field === `settings.${spec.key}` &&
                        applies(spec, runner.settings, setup?.setup.settings)
                )
        )
    );

    /** Settings the setup gives that its solver does not take. */
    const unknownKeys = $derived(
        setup && runner
            ? Object.keys(setup.setup.settings ?? {}).filter(
                  (key) => !runner.settings.some((spec) => spec.key === key)
              )
            : []
    );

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
            const solver = solvers()[0]?.id ?? 'fdtd_1d';
            const created = await edits.setups.create(store, {
                name: freshName('setup', setups),
                setup: { solver, settings: {} }
            });
            await select(store.id, 'setups', created);
        });

    const source = (target: SetupInfo) => toSource(target.setup) as SolverSetupString;

    const patchSetup = (target: SetupInfo, path: string[], value: unknown) =>
        edits.setups.update(store, target.id, {
            setup: withValue(source(target), path, value)
        });

    /** A setup moving to another solver keeps what that solver also takes. */
    function changeSolver(target: SetupInfo, solver: string) {
        const current = source(target);
        return run(() =>
            edits.setups.update(store, target.id, {
                setup: {
                    solver,
                    settings: carryOver(
                        current.settings,
                        solverById(solver)
                    ) as SolverSetupString['settings'],
                    excitations: current.excitations,
                    diagnostics: current.diagnostics?.filter((id) =>
                        solverById(solver)?.diagnostics?.some((spec) => spec.id === id)
                    )
                }
            })
        );
    }

    /** Settings grouped under "Diagnostics" show with the diagnostics. */
    const DIAGNOSTICS = 'Diagnostics';

    /** Diagnostics the setup asks for that its solver does not offer. */
    const unknownDiagnostics = $derived(
        setup && runner
            ? (setup.setup.diagnostics ?? []).filter(
                  (id) => !runner.diagnostics?.some((spec) => spec.id === id)
              )
            : []
    );

    function toggleDiagnostic(target: SetupInfo, id: string, on: boolean) {
        const current = target.setup.diagnostics ?? [];
        const offered = runner?.diagnostics?.map((spec) => spec.id) ?? [];
        const next = on
            ? offered.filter((entry) => entry === id || current.includes(entry))
            : current.filter((entry) => entry !== id);
        return run(() => patchSetup(target, ['diagnostics'], next.length ? next : undefined));
    }

    function toggleExcitation(target: SetupInfo, id: number, on: boolean) {
        const current = target.setup.excitations ?? details.excitations.map((e) => e.id);
        const next = on ? [...current, id].sort((a, b) => a - b) : current.filter((e) => e !== id);
        return run(() => patchSetup(target, ['excitations'], next));
    }

    async function remove(target: SetupInfo) {
        const answer = await ask(
            `Delete setup ‘${target.name}’?`,
            'Its jobs and their results stay.',
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer !== 'delete') return;
        await run(async () => {
            await edits.setups.remove(store, target.id);
            await select(store.id, 'setups', null);
        });
    }

    const select_ = 'control';
</script>

{#snippet settingField(target: SetupInfo, spec: SettingSpec)}
    {@const settings = target.setup}
    {@const value = settings.settings?.[spec.key]}
    {@const problem = fieldIssue(spec, target)}
    <div class="flex flex-col gap-1" title={spec.description}>
        {#if spec.kind.type === 'choice'}
            <label class="flex flex-col gap-1">
                <span class="label">{spec.label}</span>
                <select
                    class={select_}
                    value={chosen(spec, settings.settings)}
                    onchange={(event) =>
                        run(() =>
                            patchSetup(target, ['settings', spec.key], {
                                choice: event.currentTarget.value
                            })
                        )}>
                    {#each spec.kind.options as option (option.value)}
                        <option value={option.value}>
                            {option.label}
                        </option>
                    {/each}
                </select>
            </label>
        {:else}
            <OptionalExpr
                label={spec.label}
                info={value && 'expression' in value ? value : undefined}
                unit={settingUnit(spec, details.units)}
                fallback="default {describeDefault(spec, details.units)}"
                initial={defaultSource(spec, details.units)}
                commit={(expression) => patchSetup(target, ['settings', spec.key], expression)} />
        {/if}
        {#if problem}
            <p class="text-danger text-xs">{problem}</p>
        {/if}
    </div>
{/snippet}

<div class="flex h-full min-h-0">
    <EntityList
        title="Setups"
        items={setups}
        selected={setup?.id ?? null}
        select={(id) => select(store.id, 'setups', id)}
        {add}
        addLabel="New"
        empty="No setups: nothing can run yet.">
        {#snippet row(entry)}
            {@const count =
                store.model?.setup_issues.find((issues) => issues.setup === entry.id)?.issues
                    .length ?? 0}
            <div class="flex items-center gap-2">
                <span class="truncate">{entry.name}</span>
                {#if count}
                    <span class="text-danger ml-auto text-xs">
                        {count}
                        {count === 1 ? 'issue' : 'issues'}
                    </span>
                {/if}
            </div>
            <div class="text-muted truncate text-xs">{summary(entry)}</div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if setup}
            {@const target = setup}
            {@const settings = target.setup}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Setup name"
                            value={target.name}
                            commit={(name) =>
                                edits.setups.update(store, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label">Solver</span>
                        <select
                            class={select_}
                            value={settings.solver}
                            onchange={(event) => changeSolver(target, event.currentTarget.value)}>
                            {#each solvers() as solver (solver.id)}
                                <option value={solver.id}>{solver.name}</option>
                            {/each}
                            {#if !runner}
                                <option value={settings.solver} disabled>
                                    {settings.solver}{solversLoaded() ? ' (not available)' : ''}
                                </option>
                            {/if}
                        </select>
                    </label>
                    <RunButton {store} setup={target.id} primary />
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if runner}
                    <p class="text-muted text-xs">
                        Runs with <a class="hover:text-fg underline" href="/solvers">
                            {runner.name}
                        </a>
                        v{runner.version}. Settings left at their default follow the solver.
                    </p>
                {:else if solversLoaded()}
                    <p class="text-warn text-xs">
                        The job service has no solver <code>{settings.solver}</code>
                        , so this setup cannot run and its settings cannot be checked.
                        <a class="underline" href="/solvers">See the solvers</a>
                        .
                    </p>
                {/if}

                {#if listed.length}
                    <ul class="border-danger/40 bg-danger-soft grid gap-1 rounded-lg border p-2">
                        {#each listed as issue, index (index)}
                            <li class="text-xs">
                                {#if issue.field}<span class="text-muted">
                                        {issue.field}:
                                    </span>{/if}{issue.message}
                            </li>
                        {/each}
                    </ul>
                {/if}

                {#if runner}
                    {#each grouped(runner.settings) as group (group.title)}
                        {@const shown = group.specs.filter((spec) =>
                            applies(spec, runner.settings, settings.settings)
                        )}
                        {#if shown.length && group.title !== DIAGNOSTICS}
                            <section class="grid gap-2">
                                <h3 class="eyebrow">{group.title}</h3>
                                <div class="grid grid-cols-2 gap-3">
                                    {#each shown as spec (spec.key)}
                                        {@render settingField(target, spec)}
                                    {/each}
                                </div>
                            </section>
                        {/if}
                    {/each}
                {/if}

                {#if unknownKeys.length}
                    <section class="grid gap-2">
                        <h3 class="eyebrow">Not taken by {runner?.name ?? 'the solver'}</h3>
                        <ul class="grid gap-1">
                            {#each unknownKeys as key (key)}
                                <li class="flex items-center gap-2 text-sm">
                                    <code>{key}</code>
                                    <button
                                        type="button"
                                        class="btn btn-ghost ml-auto text-xs"
                                        onclick={() =>
                                            run(() =>
                                                patchSetup(target, ['settings', key], undefined)
                                            )}>
                                        Remove
                                    </button>
                                </li>
                            {/each}
                        </ul>
                    </section>
                {/if}

                <section class="grid gap-2">
                    <h3 class="eyebrow">Excitations</h3>
                    <label class="flex items-center gap-2">
                        <input
                            type="checkbox"
                            checked={settings.excitations == null}
                            onchange={(event) =>
                                run(() =>
                                    patchSetup(
                                        target,
                                        ['excitations'],
                                        event.currentTarget.checked
                                            ? undefined
                                            : details.excitations.map((e) => e.id)
                                    )
                                )} />
                        Every excitation of the project, each in its own run
                    </label>
                    {#if details.excitations.length === 0}
                        <p class="text-warn text-xs">The project has no excitations yet.</p>
                    {:else}
                        <ul class="grid gap-1 pl-6">
                            {#each details.excitations as excitation (excitation.id)}
                                <li>
                                    <label class="flex items-center gap-2">
                                        <input
                                            type="checkbox"
                                            disabled={settings.excitations == null}
                                            checked={settings.excitations == null ||
                                                settings.excitations.includes(excitation.id)}
                                            onchange={(event) =>
                                                toggleExcitation(
                                                    target,
                                                    excitation.id,
                                                    event.currentTarget.checked
                                                )} />
                                        {excitation.name}
                                    </label>
                                </li>
                            {/each}
                        </ul>
                    {/if}
                </section>
                {#if runner?.diagnostics?.length || unknownDiagnostics.length}
                    {@const wanted = settings.diagnostics ?? []}
                    {@const diagnosticSettings = (runner?.settings ?? []).filter(
                        (spec) =>
                            spec.group === DIAGNOSTICS &&
                            applies(spec, runner?.settings ?? [], settings.settings)
                    )}
                    <section class="grid gap-2">
                        <h3 class="eyebrow">{DIAGNOSTICS}</h3>
                        <p class="text-muted text-xs">
                            What the solver can tell about its own runs beyond the outputs. Each is
                            stored with the job's results, under Solver data.
                        </p>
                        <ul class="grid gap-2">
                            {#each runner?.diagnostics ?? [] as spec (spec.id)}
                                <li>
                                    <label class="flex items-start gap-2">
                                        <input
                                            type="checkbox"
                                            class="mt-0.5"
                                            checked={wanted.includes(spec.id)}
                                            onchange={(event) =>
                                                toggleDiagnostic(
                                                    target,
                                                    spec.id,
                                                    event.currentTarget.checked
                                                )} />
                                        <span class="grid gap-0.5">
                                            <span>
                                                {spec.name}
                                                <span class="text-faint text-xs">
                                                    · {spec.per_terminal ? 'per run' : 'per job'}
                                                    · {spec.cost}
                                                </span>
                                            </span>
                                            <span class="text-muted text-xs">
                                                {spec.description}
                                            </span>
                                        </span>
                                    </label>
                                </li>
                            {/each}
                            {#each unknownDiagnostics as id (id)}
                                <li class="flex items-center gap-2 text-sm">
                                    <code>{id}</code>
                                    <span class="text-warn text-xs">
                                        not offered by {runner?.name ?? 'the solver'}
                                    </span>
                                    <button
                                        type="button"
                                        class="btn btn-ghost ml-auto text-xs"
                                        onclick={() => toggleDiagnostic(target, id, false)}>
                                        Remove
                                    </button>
                                </li>
                            {/each}
                        </ul>
                        {#if diagnosticSettings.length}
                            <div class="grid grid-cols-2 gap-3">
                                {#each diagnosticSettings as spec (spec.key)}
                                    {@render settingField(target, spec)}
                                {/each}
                            </div>
                        {/if}
                    </section>
                {/if}

                {#if store.dirty || !store.model}
                    <p class="text-faint text-xs">Issues show after Update model.</p>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a setup, or create one.</p>
        {/if}
    </div>
</div>
