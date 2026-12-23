<script lang="ts">
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import {
        mesherById,
        solverById,
        solverName,
        solvers,
        solversLoaded
    } from '$lib/state/solvers.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        DriveString,
        ExprInfo,
        ModelIssue,
        SetupInfo,
        SolverSetupString
    } from '$lib/generated/editor/models';
    import type { SettingSpec } from '$lib/generated/runtime/models';
    import { checkSetup } from '$lib/state/jobs.svelte';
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
    import ExprInput from './ExprInput.svelte';
    import Help from './Help.svelte';
    import { terminalLabel } from '$lib/excitations';
    import { copiersOf } from '$lib/copies';
    import { frequencyUnits, timeUnits } from '$lib/units';
    import TextCell from './TextCell.svelte';
    import MeshPreview from './MeshPreview.svelte';
    import MeshRules from './MeshRules.svelte';
    import MeshPasses from './MeshPasses.svelte';
    import { lengthUnits } from '$lib/units';
    import PortModesView from './PortModesView.svelte';
    import LeaveOut from './LeaveOut.svelte';
    import { isLeftOut, leftOutSummary } from '$lib/leaveOut';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const setups = $derived(details.setups);
    const setup = $derived(setups.find((entry) => entry.id === selectedId()) ?? null);
    const runner = $derived(setup ? solverById(setup.setup.solver) : undefined);
    const mesher = $derived(mesherById(runner?.mesher));
    let error = $state<string | null>(null);

    function summary(entry: SetupInfo): string {
        const drives = entry.setup.simultaneous?.drives.length;
        if (drives != null) {
            return `${solverName(entry.setup.solver)} · ${drives} ${drives === 1 ? 'drive' : 'drives'} together`;
        }
        const count = entry.setup.excitations?.length;
        const runs =
            count == null
                ? 'all excitations'
                : `${count} ${count === 1 ? 'excitation' : 'excitations'}`;
        const left = leftOutSummary(entry.setup.disabled);
        return `${solverName(entry.setup.solver)} · ${runs}${left ? ` · without ${left}` : ''}`;
    }

    /** A setup's own issues, then those of its model when it leaves things out. */
    function issuesOf(id: number): ModelIssue[] {
        const entry = store.model?.setup_issues.find((report) => report.setup === id);
        return [...(entry?.issues ?? []), ...(entry?.model_issues ?? [])];
    }

    const editorIssues = $derived(setup ? issuesOf(setup.id) : []);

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
            // The first solver that solves the project's dimension.
            const dimension = store.details?.domain.dimension;
            const all = solvers();
            const solver =
                (
                    all.find((info) =>
                        dimension ? info.capabilities.dimensions.includes(dimension) : false
                    ) ?? all[0]
                )?.id ?? 'fdtd_1d';
            const created = await edits.setups.create(store, {
                name: freshName('setup', setups),
                setup: { solver, settings: {} }
            });
            await select(store.id, 'setups', created);
        });

    const source = (target: SetupInfo) => toSource(target.setup) as SolverSetupString;

    const patchSetup = (target: SetupInfo, path: (string | number)[], value: unknown) =>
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
                    simultaneous: current.simultaneous,
                    disabled: current.disabled,
                    mesh_rules: current.mesh_rules,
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

    /** Every terminal of the project: each excitation, and each mode of a port. */
    const terminals = $derived(
        details.excitations.flatMap((excitation) => {
            const modes = 'modes' in excitation.kind ? excitation.kind.modes.length : 1;
            return Array.from({ length: Math.max(modes, 1) }, (_, mode) => ({
                excitation: excitation.id,
                mode
            }));
        })
    );

    const terminalKey = (terminal: { excitation: number; mode?: number }) =>
        `${terminal.excitation}:${terminal.mode ?? 0}`;

    /** Whether an excitation has copies of its own. */
    const isCopied = (id: number) => {
        const excitation = details.excitations.find((entry) => entry.id === id);
        return !!excitation && copiersOf(details, excitation.parent, true).length > 0;
    };

    /** Solves the setup's excitations one at a time, or all together. */
    function setTogether(target: SetupInfo, together: boolean) {
        const current = source(target);
        if (together) {
            const chosen = current.excitations;
            const drives: DriveString[] = terminals
                .filter((terminal) => chosen == null || chosen.includes(terminal.excitation))
                .filter(
                    (terminal) => !isLeftOut(current.disabled, 'excitations', terminal.excitation)
                )
                .map((terminal) => ({ ...terminal, amplitude: '1', delay: '0' }));
            return run(() =>
                edits.setups.update(store, target.id, {
                    setup: { ...current, excitations: undefined, simultaneous: { drives } }
                })
            );
        }
        const driven = [...new Set(current.simultaneous?.drives.map((d) => d.excitation) ?? [])];
        return run(() =>
            edits.setups.update(store, target.id, {
                setup: {
                    ...current,
                    simultaneous: undefined,
                    excitations: driven.length ? driven.sort((a, b) => a - b) : undefined
                }
            })
        );
    }

    const drivesOf = (target: SetupInfo) => source(target).simultaneous?.drives ?? [];

    const setDrives = (target: SetupInfo, drives: DriveString[]) =>
        run(() => patchSetup(target, ['simultaneous', 'drives'], drives));

    function addDrive(target: SetupInfo) {
        const used = drivesOf(target).map(terminalKey);
        const left = target.setup.disabled;
        const free = terminals.find(
            (terminal) =>
                !used.includes(terminalKey(terminal)) &&
                !isLeftOut(left, 'excitations', terminal.excitation)
        );
        if (!free) return;
        return setDrives(target, [...drivesOf(target), { ...free, amplitude: '1', delay: '0' }]);
    }

    /** A drive's field, or its default when the setup leaves it out. */
    const driveField = (info: ExprInfo | undefined, fallback: number): ExprInfo =>
        info ?? { expression: String(fallback), value: { kind: 'value', value: fallback } };

    async function remove(target: SetupInfo) {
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
        {remove}
        {add}
        addLabel="New"
        empty="No setups: nothing can run yet.">
        {#snippet row(entry)}
            {@const count = issuesOf(entry.id).length}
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
                        <span class="label flex items-center gap-1">
                            Solver
                            <Help title="Solver">
                                <p>Settings left at their default follow the solver.</p>
                            </Help>
                        </span>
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
                        v{runner.version}.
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
                                {#if mesher && group.specs.some( (spec) => mesher.settings.some((own) => own.key === spec.key) )}
                                    <MeshPreview
                                        {store}
                                        setup={target.id}
                                        {mesher}
                                        changed={settings.settings} />
                                    {#if runner?.settings.some((spec) => spec.key === 'cells_per_wavelength')}
                                        <MeshPasses {store} setup={target.id} />
                                    {/if}
                                {/if}
                                {#if group.title === 'Ports'}
                                    <PortModesView
                                        {store}
                                        setup={target.id}
                                        changed={settings.settings} />
                                {/if}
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
                                        aria-label="Remove setting"
                                        title="Remove setting"
                                        class="text-danger hover:bg-danger-soft ml-auto rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                        onclick={() =>
                                            run(() =>
                                                patchSetup(target, ['settings', key], undefined)
                                            )}>
                                        <Icon icon={trash} class="size-4" />
                                    </button>
                                </li>
                            {/each}
                        </ul>
                    </section>
                {/if}

                <section class="grid gap-2">
                    <h3 class="eyebrow">Excitations</h3>
                    <div class="flex gap-4" role="radiogroup" aria-label="How excitations run">
                        <label class="flex items-center gap-2">
                            <input
                                type="radio"
                                name="together-{target.id}"
                                checked={settings.simultaneous == null}
                                onchange={() => setTogether(target, false)} />
                            One at a time
                        </label>
                        <label class="flex items-center gap-2">
                            <input
                                type="radio"
                                name="together-{target.id}"
                                checked={settings.simultaneous != null}
                                onchange={() => setTogether(target, true)} />
                            Together, in one run
                            <Help title="Together, in one run">
                                <p>
                                    Each drive is its excitation's signal times its amplitude,
                                    starting after its delay.
                                </p>
                                <p>
                                    A phase shifts it further by its share of a period of the phase
                                    frequency, as CST's phase shift does; a negative phase by its
                                    turn up to 360°.
                                </p>
                                <p>
                                    The run gives no S-parameters; spectra are divided by the
                                    reference signal's.
                                </p>
                                <!-- prettier-ignore -->
                                <p>
                                    A drive of a copied excitation drives every copy, or only the
                                    copy it names; its fields may use the copy's <code>$i</code>,
                                    <code>$j</code>,
                                    <code>$k</code>
                                    and
                                    <code>$n</code>, as a phase of
                                    <code>−90 * $i</code>
                                    steers a row.
                                </p>
                            </Help>
                        </label>
                    </div>
                    {#if settings.simultaneous}
                        {@const together = settings.simultaneous}
                        {@const drives = drivesOf(target)}
                        <table class="w-full text-sm">
                            <thead>
                                <tr class="text-muted text-left text-xs">
                                    <th class="font-normal">Excitation</th>
                                    {#if together.drives.some((d) => isCopied(d.excitation))}
                                        <th class="font-normal">Copy</th>
                                    {/if}
                                    <th class="font-normal">Amplitude</th>
                                    <th class="font-normal">
                                        Delay ({timeUnits[details.units.time]})
                                    </th>
                                    <th class="font-normal">Phase (°)</th>
                                    <th><span class="sr-only">Actions</span></th>
                                </tr>
                            </thead>
                            <tbody>
                                {#each together.drives as drive, index (index)}
                                    {@const issue = issues.find((entry) =>
                                        entry.field?.startsWith(`simultaneous.drives[${index}]`)
                                    )}
                                    <tr>
                                        <td class="pr-2">
                                            <select
                                                class="control w-full min-w-32"
                                                aria-label="Drive {index + 1} excitation"
                                                value={terminalKey(drive)}
                                                onchange={(event) => {
                                                    const [excitation, mode] =
                                                        event.currentTarget.value
                                                            .split(':')
                                                            .map(Number);
                                                    return run(() =>
                                                        patchSetup(
                                                            target,
                                                            ['simultaneous', 'drives', index],
                                                            {
                                                                ...drives[index],
                                                                excitation,
                                                                mode,
                                                                copy: undefined
                                                            }
                                                        )
                                                    );
                                                }}>
                                                {#each terminals as terminal (terminalKey(terminal))}
                                                    <option
                                                        value={terminalKey(terminal)}
                                                        disabled={isLeftOut(
                                                            settings.disabled,
                                                            'excitations',
                                                            terminal.excitation
                                                        )}>
                                                        {terminalLabel(details, terminal, true)}
                                                    </option>
                                                {/each}
                                            </select>
                                        </td>
                                        {#if together.drives.some((d) => isCopied(d.excitation))}
                                            <td class="pr-2">
                                                {#if isCopied(drive.excitation)}
                                                    <input
                                                        type="number"
                                                        min="0"
                                                        step="1"
                                                        class="control w-16"
                                                        placeholder="all"
                                                        title="One copy by its number; empty, every copy"
                                                        aria-label="Drive {index + 1} copy"
                                                        value={drive.copy ?? ''}
                                                        onchange={(event) => {
                                                            const text = event.currentTarget.value;
                                                            return run(() =>
                                                                patchSetup(
                                                                    target,
                                                                    [
                                                                        'simultaneous',
                                                                        'drives',
                                                                        index
                                                                    ],
                                                                    {
                                                                        ...drives[index],
                                                                        copy:
                                                                            text === ''
                                                                                ? undefined
                                                                                : Number(text)
                                                                    }
                                                                )
                                                            );
                                                        }} />
                                                {/if}
                                            </td>
                                        {/if}
                                        <td class="pr-2">
                                            <ExprInput
                                                info={driveField(drive.amplitude, 1)}
                                                commit={(expression) =>
                                                    patchSetup(
                                                        target,
                                                        [
                                                            'simultaneous',
                                                            'drives',
                                                            index,
                                                            'amplitude'
                                                        ],
                                                        expression
                                                    )} />
                                        </td>
                                        <td class="pr-2">
                                            <ExprInput
                                                info={driveField(drive.delay, 0)}
                                                unit={timeUnits[details.units.time]}
                                                commit={(expression) =>
                                                    patchSetup(
                                                        target,
                                                        ['simultaneous', 'drives', index, 'delay'],
                                                        expression
                                                    )} />
                                        </td>
                                        <td class="pr-2">
                                            <ExprInput
                                                info={driveField(drive.phase, 0)}
                                                unit="°"
                                                commit={(expression) =>
                                                    patchSetup(
                                                        target,
                                                        ['simultaneous', 'drives', index, 'phase'],
                                                        expression
                                                    )} />
                                        </td>
                                        <td>
                                            <button
                                                type="button"
                                                class="text-danger hover:bg-danger-soft rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                                aria-label="Remove drive {index + 1}"
                                                title="Remove drive {index + 1}"
                                                onclick={() =>
                                                    setDrives(
                                                        target,
                                                        drives.filter((_, other) => other !== index)
                                                    )}>
                                                <Icon icon={trash} class="size-4" />
                                            </button>
                                        </td>
                                    </tr>
                                    {#if issue}
                                        <tr>
                                            <td colspan="6" class="text-danger text-xs">
                                                {issue.message}
                                            </td>
                                        </tr>
                                    {/if}
                                {/each}
                            </tbody>
                        </table>
                        <div class="flex flex-wrap items-center gap-3">
                            <button
                                type="button"
                                class="btn text-xs"
                                disabled={drives.length >= terminals.length}
                                onclick={() => addDrive(target)}>
                                Add drive
                            </button>
                            <label class="ml-auto flex items-center gap-2 text-sm">
                                Reference signal
                                <select
                                    class="control"
                                    value={together.reference_signal ?? ''}
                                    onchange={(event) =>
                                        run(() =>
                                            patchSetup(
                                                target,
                                                ['simultaneous', 'reference_signal'],
                                                event.currentTarget.value === ''
                                                    ? undefined
                                                    : Number(event.currentTarget.value)
                                            )
                                        )}>
                                    <option value="">The first drive's signal</option>
                                    {#each details.signals as signal (signal.id)}
                                        <option value={signal.id}>{signal.name}</option>
                                    {/each}
                                </select>
                            </label>
                        </div>
                        {#if together.drives.some((drive) => drive.phase != null) || together.phase_frequency != null}
                            <div class="max-w-xs">
                                <OptionalExpr
                                    label="Phase frequency"
                                    info={together.phase_frequency ?? undefined}
                                    unit={frequencyUnits[details.units.frequency]}
                                    fallback="the middle of the frequencies of interest"
                                    initial="1"
                                    commit={(expression) =>
                                        patchSetup(
                                            target,
                                            ['simultaneous', 'phase_frequency'],
                                            expression
                                        )} />
                                {#if issues.find( (entry) => entry.field?.startsWith('simultaneous.phase_frequency') )}
                                    <p class="text-danger text-xs">
                                        {issues.find((entry) =>
                                            entry.field?.startsWith('simultaneous.phase_frequency')
                                        )?.message}
                                    </p>
                                {/if}
                            </div>
                        {/if}
                    {:else}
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
                            Every excitation of the project
                        </label>
                        {#if details.excitations.length === 0}
                            <p class="text-warn text-xs">The project has no excitations yet.</p>
                        {:else}
                            <ul class="grid gap-1 pl-6">
                                {#each details.excitations as excitation (excitation.id)}
                                    {@const left = isLeftOut(
                                        settings.disabled,
                                        'excitations',
                                        excitation.id
                                    )}
                                    <li>
                                        <label
                                            class="flex items-center gap-2"
                                            class:text-muted={left}>
                                            <input
                                                type="checkbox"
                                                disabled={settings.excitations == null || left}
                                                checked={!left &&
                                                    (settings.excitations == null ||
                                                        settings.excitations.includes(
                                                            excitation.id
                                                        ))}
                                                onchange={(event) =>
                                                    toggleExcitation(
                                                        target,
                                                        excitation.id,
                                                        event.currentTarget.checked
                                                    )} />
                                            {excitation.name}
                                            {#if left}
                                                <span class="text-faint text-xs">left out</span>
                                            {/if}
                                        </label>
                                    </li>
                                {/each}
                            </ul>
                        {/if}
                    {/if}
                </section>
                <LeaveOut
                    {details}
                    setup={source(target)}
                    commit={(next) =>
                        run(() => edits.setups.update(store, target.id, { setup: next }))} />
                {#if runner?.capabilities.mesh_rules || settings.mesh_rules?.length}
                    <MeshRules
                        {details}
                        setup={source(target)}
                        rules={settings.mesh_rules ?? []}
                        unit={lengthUnits[details.units.length]}
                        commit={(next) =>
                            run(() => edits.setups.update(store, target.id, { setup: next }))} />
                {/if}
                {#if runner?.diagnostics?.length || unknownDiagnostics.length}
                    {@const wanted = settings.diagnostics ?? []}
                    {@const diagnosticSettings = (runner?.settings ?? []).filter(
                        (spec) =>
                            spec.group === DIAGNOSTICS &&
                            applies(spec, runner?.settings ?? [], settings.settings)
                    )}
                    <section class="grid gap-2">
                        <div class="flex items-center gap-1.5">
                            <h3 class="eyebrow">{DIAGNOSTICS}</h3>
                            <Help title={DIAGNOSTICS}>
                                <p>
                                    What the solver can tell about its own runs beyond the outputs.
                                </p>
                                <p>Each is stored with the job's results, under Solver data.</p>
                            </Help>
                        </div>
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
                                    <span class="text-muted text-xs">
                                        not offered by {runner?.name ?? 'the solver'}
                                    </span>
                                    <button
                                        type="button"
                                        aria-label="Remove diagnostic"
                                        title="Remove diagnostic"
                                        class="text-danger hover:bg-danger-soft ml-auto rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                        onclick={() => toggleDiagnostic(target, id, false)}>
                                        <Icon icon={trash} class="size-4" />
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
                    <p class="text-faint text-xs">Issues show after Check project.</p>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a setup, or create one.</p>
        {/if}
    </div>
</div>
