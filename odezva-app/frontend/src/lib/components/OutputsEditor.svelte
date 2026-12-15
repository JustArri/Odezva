<script lang="ts">
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type {
        Component,
        MonitorField,
        OutputInfo,
        OutputKindString,
        ProbeField,
        SamplingString
    } from '$lib/generated/models';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import { constant, domainExtent } from '$lib/geometry';
    import { formatNumber, frequencyUnits, lengthUnits, timeUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const outputs = $derived(details.outputs);
    const output = $derived(outputs.find((entry) => entry.id === selectedId()) ?? null);
    const units = $derived({
        length: lengthUnits[details.units.length],
        frequency: frequencyUnits[details.units.frequency],
        time: timeUnits[details.units.time]
    });
    const ports = $derived(details.excitations.filter((e) => e.kind.type === 'port'));
    let error = $state<string | null>(null);

    type OutputType = OutputKindString['type'];
    const types: Record<OutputType, string> = {
        field_probe: 'Field probe',
        field_monitor: 'Field monitor',
        s_parameters: 'S-parameters'
    };
    const shortNames: Record<OutputType, string> = {
        field_probe: 'Probe',
        field_monitor: 'Monitor',
        s_parameters: 'S-params'
    };
    const probeFields: Record<ProbeField, string> = { e: 'E', h: 'H' };
    const monitorFields: Record<MonitorField, string> = {
        e: 'E',
        h: 'H',
        power_flow: 'Power flow S',
        current_density: 'Current density J'
    };
    const components: Component[] = ['x', 'y', 'z'];

    function middle(): string {
        const extent = domainExtent(details);
        return extent ? formatNumber((extent.box.start + extent.box.end) / 2) : '0';
    }

    function defaults(type: OutputType): OutputKindString {
        switch (type) {
            case 'field_probe':
                return { type, field: 'e', component: 'x', position: middle() };
            case 'field_monitor': {
                const end = constant(details.frequency_range.end.value);
                const start = constant(details.frequency_range.start.value);
                const center = start != null && end != null ? formatNumber((start + end) / 2) : '1';
                return { type, field: 'e', at: { type: 'frequency', frequency: center } };
            }
            case 's_parameters':
                return { type };
        }
    }

    function samplingDefaults(type: SamplingString['type']): SamplingString {
        if (type === 'frequency') return (defaults('field_monitor') as { at: SamplingString }).at;
        return { type, start: '0', end: '1', step: '0.01' };
    }

    function summary(entry: OutputInfo): string {
        const kind = entry.kind;
        switch (kind.type) {
            case 'field_probe':
                return `${probeFields[kind.field]}${kind.component} at z = ${kind.position.expression} ${units.length}`;
            case 'field_monitor':
                return kind.at.type === 'frequency'
                    ? `${monitorFields[kind.field]} at ${kind.at.frequency.expression} ${units.frequency}`
                    : `${monitorFields[kind.field]} over time`;
            case 's_parameters': {
                const count = kind.ports?.length ?? ports.length;
                return `S-parameters · ${kind.ports ? count : 'all'} ${count === 1 ? 'port' : 'ports'}`;
            }
        }
    }

    async function run(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const add = (type: OutputType) =>
        run(async () => {
            const base = { field_probe: 'probe', field_monitor: 'monitor', s_parameters: 'S' }[
                type
            ];
            const created = ok(
                await api.createOutput(store.id, {
                    name: freshName(base, outputs),
                    kind: defaults(type)
                })
            );
            await select(store.id, 'outputs', created.data.id);
        });

    const patchKind = (target: OutputInfo, path: string[], value: unknown) =>
        api.updateOutput(store.id, target.id, {
            kind: withValue(toSource(target.kind), path, value) as OutputKindString
        });

    function togglePort(target: OutputInfo, port: number, on: boolean) {
        if (target.kind.type !== 's_parameters') return;
        const current = target.kind.ports ?? ports.map((p) => p.id);
        const next = on
            ? [...current, port].sort((a, b) => a - b)
            : current.filter((p) => p !== port);
        return run(() => patchKind(target, ['ports'], next));
    }

    async function remove(target: OutputInfo) {
        const answer = await ask(`Delete output ‘${target.name}’?`, 'This cannot be undone.', [
            { label: 'Delete', value: 'delete', tone: 'danger' }
        ]);
        if (answer !== 'delete') return;
        await run(async () => {
            await api.deleteOutput(store.id, target.id);
            await select(store.id, 'outputs', null);
        });
    }

    const select_ =
        'rounded border border-line bg-raised px-2 py-1 outline-none focus:border-accent';
</script>

<div class="flex h-full min-h-0">
    <div class="flex min-h-0 flex-col">
        <EntityList
            title="Outputs"
            items={outputs}
            selected={output?.id ?? null}
            select={(id) => select(store.id, 'outputs', id)}
            empty="No outputs: runs record nothing.">
            {#snippet row(entry)}
                <div class="truncate">{entry.name}</div>
                <div class="text-muted truncate text-xs">{summary(entry)}</div>
            {/snippet}
        </EntityList>
        <div class="border-line flex w-72 gap-1 border-t border-r p-2">
            {#each Object.entries(types) as [type, label] (type)}
                <button
                    type="button"
                    class="border-line hover:bg-hover flex-1 rounded border px-1 py-1 text-xs"
                    title="Add a {label.toLowerCase()}"
                    onclick={() => add(type as OutputType)}>
                    + {shortNames[type as OutputType]}
                </button>
            {/each}
        </div>
    </div>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if output}
            {@const target = output}
            {@const kind = target.kind}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex items-end gap-3">
                    <div class="flex flex-1 flex-col gap-1">
                        <span class="text-muted text-xs">Name</span>
                        <TextCell
                            boxed
                            label="Output name"
                            value={target.name}
                            commit={(name) =>
                                api.updateOutput(store.id, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Type</span>
                        <select
                            class={select_}
                            value={kind.type}
                            onchange={(event) =>
                                run(() =>
                                    api.updateOutput(store.id, target.id, {
                                        kind: defaults(event.currentTarget.value as OutputType)
                                    })
                                )}>
                            {#each Object.entries(types) as [value, label] (value)}
                                <option {value}>{label}</option>
                            {/each}
                        </select>
                    </label>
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

                {#if kind.type === 'field_probe'}
                    <p class="text-muted">
                        Records one field component at a point over time; its spectrum comes with
                        it.
                    </p>
                    <div class="grid grid-cols-3 gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="text-muted text-xs">Field</span>
                            <select
                                class={select_}
                                value={kind.field}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['field'], event.currentTarget.value)
                                    )}>
                                {#each Object.entries(probeFields) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1">
                            <span class="text-muted text-xs">Component</span>
                            <select
                                class={select_}
                                value={kind.component}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['component'], event.currentTarget.value)
                                    )}>
                                {#each components as value (value)}
                                    <option {value}>{value}</option>
                                {/each}
                            </select>
                        </label>
                        <ExprInput
                            label="Position z"
                            unit={units.length}
                            info={kind.position}
                            commit={(value) => patchKind(target, ['position'], value)} />
                    </div>
                {:else if kind.type === 'field_monitor'}
                    <p class="text-muted">
                        Records a field along the whole domain, at one frequency or at times.
                    </p>
                    <div class="grid grid-cols-2 gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="text-muted text-xs">Quantity</span>
                            <select
                                class={select_}
                                value={kind.field}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['field'], event.currentTarget.value)
                                    )}>
                                {#each Object.entries(monitorFields) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1">
                            <span class="text-muted text-xs">Sampling</span>
                            <select
                                class={select_}
                                value={kind.at.type}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['at'],
                                            samplingDefaults(
                                                event.currentTarget.value as SamplingString['type']
                                            )
                                        )
                                    )}>
                                <option value="frequency">At a frequency</option>
                                <option value="times">At times</option>
                            </select>
                        </label>
                    </div>
                    {#if kind.at.type === 'frequency'}
                        <div class="grid grid-cols-2 gap-3">
                            <ExprInput
                                label="Frequency"
                                unit={units.frequency}
                                info={kind.at.frequency}
                                commit={(value) => patchKind(target, ['at', 'frequency'], value)} />
                        </div>
                    {:else}
                        {@const at = kind.at}
                        <div class="grid grid-cols-3 gap-3">
                            {#each ['start', 'end', 'step'] as const as key (key)}
                                <ExprInput
                                    label={key[0].toUpperCase() + key.slice(1)}
                                    unit={units.time}
                                    info={at[key]}
                                    commit={(value) => patchKind(target, ['at', key], value)} />
                            {/each}
                        </div>
                    {/if}
                {:else}
                    {@const chosen = kind.ports ?? null}
                    <p class="text-muted">
                        The scattering matrix between ports, over the frequency range. Each port it
                        names must be excited by the setup that runs it.
                    </p>
                    <label class="flex items-center gap-2">
                        <input
                            type="checkbox"
                            checked={chosen == null}
                            onchange={(event) =>
                                run(() =>
                                    patchKind(
                                        target,
                                        ['ports'],
                                        event.currentTarget.checked
                                            ? undefined
                                            : ports.map((p) => p.id)
                                    )
                                )} />
                        Every port of the project
                    </label>
                    {#if ports.length === 0}
                        <p class="text-warn text-xs">The project has no ports yet.</p>
                    {:else}
                        <ul class="grid gap-1 pl-6">
                            {#each ports as port (port.id)}
                                <li>
                                    <label class="flex items-center gap-2">
                                        <input
                                            type="checkbox"
                                            disabled={chosen == null}
                                            checked={chosen == null || chosen.includes(port.id)}
                                            onchange={(event) =>
                                                togglePort(
                                                    target,
                                                    port.id,
                                                    event.currentTarget.checked
                                                )} />
                                        {port.name}
                                    </label>
                                </li>
                            {/each}
                        </ul>
                    {/if}
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select an output, or add one.</p>
        {/if}
    </div>
</div>
