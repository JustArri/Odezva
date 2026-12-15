<script lang="ts">
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { SetupInfo, SolverSetupString, StopCriterionString } from '$lib/generated/models';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import { lengthUnits, timeUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import RunButton from './RunButton.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const setups = $derived(details.setups);
    const setup = $derived(setups.find((entry) => entry.id === selectedId()) ?? null);
    const length = $derived(lengthUnits[details.units.length]);
    const time = $derived(timeUnits[details.units.time]);
    let error = $state<string | null>(null);

    type Solver = SolverSetupString['solver'];
    const solvers: Record<Solver, string> = {
        time_domain: 'Time domain',
        frequency_domain: 'Frequency domain'
    };

    /** A new setup keeps the mesh and the excitations of the one it replaces. */
    function defaults(solver: Solver, from?: SetupInfo): SolverSetupString {
        const previous = from ? toSource(from.setup) : null;
        const mesh = previous?.mesh ?? { cells_per_wavelength: '20', min_cell_size: '0.01' };
        const excitations = previous?.excitations;
        if (solver === 'time_domain') {
            return {
                solver,
                mesh,
                excitations,
                stop: { type: 'energy_decay', level_db: '-40' }
            };
        }
        return { solver, mesh, excitations, points: '101' };
    }

    function stopDefaults(type: StopCriterionString['type']): StopCriterionString {
        return type === 'energy_decay' ? { type, level_db: '-40' } : { type, time: '10' };
    }

    function summary(entry: SetupInfo): string {
        const count = entry.setup.excitations?.length;
        const runs =
            count == null
                ? 'all excitations'
                : `${count} ${count === 1 ? 'excitation' : 'excitations'}`;
        return `${solvers[entry.setup.solver]} · ${runs}`;
    }

    const issues = $derived(
        setup
            ? (store.model?.setup_issues.find((entry) => entry.setup === setup.id)?.issues ?? [])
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
            const created = ok(
                await api.createSetup(store.id, {
                    name: freshName('setup', setups),
                    setup: defaults('time_domain')
                })
            );
            await select(store.id, 'setups', created.data.id);
        });

    const patchSetup = (target: SetupInfo, path: string[], value: unknown) =>
        api.updateSetup(store.id, target.id, {
            setup: withValue(toSource(target.setup), path, value) as SolverSetupString
        });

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
            await api.deleteSetup(store.id, target.id);
            await select(store.id, 'setups', null);
        });
    }

    const select_ =
        'rounded border border-line bg-raised px-2 py-1 outline-none focus:border-accent';
</script>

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
                <div class="flex items-end gap-3">
                    <div class="flex flex-1 flex-col gap-1">
                        <span class="text-muted text-xs">Name</span>
                        <TextCell
                            boxed
                            label="Setup name"
                            value={target.name}
                            commit={(name) =>
                                api.updateSetup(store.id, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Solver</span>
                        <select
                            class={select_}
                            value={settings.solver}
                            onchange={(event) =>
                                run(() =>
                                    api.updateSetup(store.id, target.id, {
                                        setup: defaults(event.currentTarget.value as Solver, target)
                                    })
                                )}>
                            {#each Object.entries(solvers) as [value, label] (value)}
                                <option {value}>{label}</option>
                            {/each}
                        </select>
                    </label>
                    <RunButton {store} setup={target.id} primary />
                    <button
                        type="button"
                        class="text-danger hover:bg-danger-soft rounded px-2.5 py-1"
                        onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                {#if issues.length}
                    <ul class="border-danger/40 bg-danger-soft grid gap-1 rounded border p-2">
                        {#each issues as issue, index (index)}
                            <li class="text-xs">
                                {#if issue.field}<span class="text-muted">
                                        {issue.field}:
                                    </span>{/if}{issue.message}
                            </li>
                        {/each}
                    </ul>
                {/if}

                <section class="grid gap-2">
                    <h3 class="text-muted text-xs font-medium tracking-wide uppercase">Mesh</h3>
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Cells per wavelength"
                            info={settings.mesh.cells_per_wavelength}
                            commit={(value) =>
                                patchSetup(target, ['mesh', 'cells_per_wavelength'], value)} />
                        <ExprInput
                            label="Minimum cell size"
                            unit={length}
                            info={settings.mesh.min_cell_size}
                            commit={(value) =>
                                patchSetup(target, ['mesh', 'min_cell_size'], value)} />
                    </div>
                </section>

                {#if settings.solver === 'time_domain'}
                    {@const stop = settings.stop}
                    <section class="grid gap-2">
                        <h3 class="text-muted text-xs font-medium tracking-wide uppercase">Stop</h3>
                        <div class="grid grid-cols-2 gap-3">
                            <label class="flex flex-col gap-1">
                                <span class="text-muted text-xs">When</span>
                                <select
                                    class={select_}
                                    value={stop.type}
                                    onchange={(event) =>
                                        run(() =>
                                            patchSetup(
                                                target,
                                                ['stop'],
                                                stopDefaults(
                                                    event.currentTarget
                                                        .value as StopCriterionString['type']
                                                )
                                            )
                                        )}>
                                    <option value="energy_decay">Energy has decayed</option>
                                    <option value="duration">After a duration</option>
                                </select>
                            </label>
                            {#if stop.type === 'energy_decay'}
                                <ExprInput
                                    label="Level"
                                    unit="dB"
                                    info={stop.level_db}
                                    commit={(value) =>
                                        patchSetup(target, ['stop', 'level_db'], value)} />
                            {:else}
                                <ExprInput
                                    label="Duration"
                                    unit={time}
                                    info={stop.time}
                                    commit={(value) =>
                                        patchSetup(target, ['stop', 'time'], value)} />
                            {/if}
                        </div>
                    </section>
                    <section class="grid grid-cols-2 gap-3">
                        <OptionalExpr
                            label="Frequency points"
                            info={settings.frequency_points}
                            fallback="1001 across the frequency range"
                            initial="1001"
                            commit={(value) => patchSetup(target, ['frequency_points'], value)} />
                    </section>
                {:else}
                    <section class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Frequency points"
                            info={settings.points}
                            commit={(value) => patchSetup(target, ['points'], value)} />
                    </section>
                {/if}

                <section class="grid gap-2">
                    <h3 class="text-muted text-xs font-medium tracking-wide uppercase">
                        Excitations
                    </h3>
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
                {#if store.dirty || !store.model}
                    <p class="text-faint text-xs">Issues show after Update model.</p>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a setup, or create one.</p>
        {/if}
    </div>
</div>
