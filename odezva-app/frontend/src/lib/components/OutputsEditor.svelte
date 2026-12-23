<script lang="ts">
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formPane, formWidth, workspaceCanvas } from '$lib/state/workspace';
    import PaneResizer from './PaneResizer.svelte';
    import { monitorFields, precisions, probeFields, surfaceFields } from '$lib/outputs';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        BandExprInfo,
        Component,
        ConversionExprInfo,
        MonitorField,
        Orders,
        OutputInfo,
        OutputKindExprInfo,
        OutputKindString,
        RegionExprInfo,
        SamplingString
    } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import { constant } from '$lib/geometry';
    import {
        axesOf,
        boxRegion,
        domainRanges,
        middlePoint,
        pointText,
        regionText
    } from '$lib/points';
    import { formatNumber, frequencyUnits, lengthUnits, timeUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import AnchorField from './AnchorField.svelte';
    import ExprInput from './ExprInput.svelte';
    import Help from './Help.svelte';
    import ParentField from './ParentField.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();

    const details = $derived(store.details!);
    const outputs = $derived(details.outputs);
    const output = $derived(outputs.find((entry) => entry.id === selectedId()) ?? null);
    const units = $derived({
        length: lengthUnits[details.units.length],
        frequency: frequencyUnits[details.units.frequency],
        time: timeUnits[details.units.time]
    });
    const ports = $derived(details.excitations.filter((e) => 'modes' in e.kind));
    const dimension = $derived(details.domain.dimension);
    const axes = $derived(axesOf(dimension));
    const columns = $derived(axes.length === 3 ? 'grid-cols-3' : 'grid-cols-2');
    let error = $state<string | null>(null);

    type OutputType = OutputKindString['type'];
    const types: Record<OutputType, string> = {
        field_probe: 'Field probe',
        field_monitor: 'Field monitor',
        voltage: 'Voltage',
        current: 'Current',
        s_parameters: 'S-parameters',
        energy_balance: 'Energy balance',
        port_signals: 'Port signals',
        far_field: 'Far field'
    };
    const shortNames: Record<OutputType, string> = {
        field_probe: 'Probe',
        field_monitor: 'Monitor',
        voltage: 'Voltage',
        current: 'Current',
        s_parameters: 'S-params',
        energy_balance: 'Balance',
        port_signals: 'Ports',
        far_field: 'Far field'
    };
    /** The types a project of this dimension can have: a 1D field fills whole planes and has
     * no far field, nor paths and loops to take a voltage or current along. */
    const offered = $derived(
        (Object.keys(types) as OutputType[]).filter(
            (type) => !['far_field', 'voltage', 'current'].includes(type) || dimension !== 'one'
        )
    );
    const components: Component[] = ['x', 'y', 'z'];

    /** The middle of the frequencies of interest, as written in the project's unit. */
    function centerFrequency(): string {
        const end = constant(details.frequencies_of_interest.end.value);
        const start = constant(details.frequencies_of_interest.start.value);
        return start != null && end != null ? formatNumber((start + end) / 2) : '1';
    }

    function defaults(type: OutputType): OutputKindString {
        switch (type) {
            case 'field_probe':
                return { type, field: 'e', component: 'x', position: middlePoint(details) };
            case 'field_monitor':
                return {
                    type,
                    field: 'e',
                    at: { type: 'frequency', frequency: centerFrequency() }
                };
            case 'far_field':
                return { type, frequency: centerFrequency() };
            case 'voltage': {
                const { min, max } = boxRegion(details);
                return { type, position: min, end: max };
            }
            case 'current': {
                // In 3D a rectangle flat along z through the middle.
                const { min, max } = boxRegion(details);
                if (dimension === 'three') {
                    const z = middlePoint(details).z;
                    return { type, region: { min: { ...min, z }, max: { ...max, z } } };
                }
                return { type, region: { min, max } };
            }
            case 's_parameters':
            case 'energy_balance':
            case 'port_signals':
                return { type };
        }
    }

    /** From zero to twice the end of the frequencies of interest. */
    function bandDefaults() {
        const end = constant(details.frequencies_of_interest.end.value);
        return { start: '0', end: end != null ? formatNumber(2 * end) : '1' };
    }

    /** Orders −1 to 1 of a modulation at the width of the frequencies of interest. */
    function conversionDefaults() {
        const start = constant(details.frequencies_of_interest.start.value);
        const end = constant(details.frequencies_of_interest.end.value);
        const width = start != null && end != null && end > start ? end - start : 1;
        return { modulation_frequency: formatNumber(width), orders: { min: -1, max: 1 } };
    }

    function setOrder(target: OutputInfo, orders: Orders, key: keyof Orders, text: string) {
        const value = Number(text);
        if (!Number.isInteger(value)) return;
        return run(() => patchKind(target, ['conversion', 'orders'], { ...orders, [key]: value }));
    }

    function samplingDefaults(type: SamplingString['type']): SamplingString {
        if (type === 'frequency') return (defaults('field_monitor') as { at: SamplingString }).at;
        // Left alone, the solver takes at least 20 snapshots per period of
        // the highest frequency of interest.
        return { type, start: '0' };
    }

    function summary(entry: OutputInfo): string {
        const kind = entry.kind;
        switch (kind.type) {
            case 'field_probe': {
                const probe = `${probeFields[kind.field]}${kind.component} at ${pointText(kind.position, dimension)} ${units.length}`;
                return kind.conversion ? `${probe} · conversion` : probe;
            }
            case 'voltage':
                return `V from ${pointText(kind.position, dimension)} to ${pointText(kind.end, dimension)} ${units.length}`;
            case 'current':
                return `I around ${regionText(kind.region, dimension)} ${units.length}`;
            case 'field_monitor': {
                const at =
                    kind.at.type === 'frequency'
                        ? `${monitorFields[kind.field]} at ${kind.at.frequency.expression} ${units.frequency}`
                        : `${monitorFields[kind.field]} over time`;
                const region = kind.region;
                return region ? `${at} · ${regionText(region, dimension)} ${units.length}` : at;
            }
            case 's_parameters': {
                const count = kind.ports?.length ?? ports.length;
                const matrix = `S-parameters · ${kind.ports ? count : 'all'} ${count === 1 ? 'port' : 'ports'}`;
                return kind.conversion ? `${matrix} · conversion` : matrix;
            }
            case 'energy_balance':
                return 'Where each run’s power goes';
            case 'port_signals': {
                const count = kind.ports?.length ?? ports.length;
                const signals = `Port waves · ${kind.ports ? count : 'all'} ${count === 1 ? 'port' : 'ports'}`;
                return kind.band
                    ? `${signals} · ${kind.band.start.expression} to ${kind.band.end.expression} ${units.frequency}`
                    : signals;
            }
            case 'far_field': {
                const at = `Far field at ${kind.frequency.expression} ${units.frequency}`;
                return kind.region
                    ? `${at} · ${regionText(kind.region, dimension)} ${units.length}`
                    : at;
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
            const base = {
                field_probe: 'probe',
                field_monitor: 'monitor',
                voltage: 'V',
                current: 'I',
                s_parameters: 'S',
                energy_balance: 'balance',
                port_signals: 'ports',
                far_field: 'far field'
            }[type];
            const created = await edits.outputs.create(store, {
                name: freshName(base, outputs),
                kind: defaults(type)
            });
            await select(store.id, 'outputs', created);
        });

    /** The kinds with points, which can sit in a node. */
    const placeable = new Set(['field_probe', 'voltage', 'current', 'field_monitor', 'far_field']);

    const patchKind = (target: OutputInfo, path: string[], value: unknown) =>
        edits.outputs.update(store, target.id, {
            kind: withValue(toSource(target.kind), path, value) as OutputKindString
        });

    function togglePort(target: OutputInfo, port: number, on: boolean) {
        if (target.kind.type !== 's_parameters' && target.kind.type !== 'port_signals') return;
        const current = target.kind.ports ?? ports.map((p) => p.id);
        const next = on
            ? [...current, port].sort((a, b) => a - b)
            : current.filter((p) => p !== port);
        return run(() => patchKind(target, ['ports'], next));
    }

    async function remove(target: OutputInfo) {
        await run(async () => {
            await edits.outputs.remove(store, target.id);
            await select(store.id, 'outputs', null);
        });
    }

    const select_ = 'control';
</script>

{#snippet typeHelp(kind: OutputKindExprInfo)}
    {#if kind.type === 'field_probe'}
        <p>Records one field component at a point over time; its spectrum comes with it.</p>
    {:else if kind.type === 'voltage'}
        <p>
            Records the voltage <code>∫E·dl</code>
            from one point to the other over time, with its spectrum.
        </p>
        <p>
            It runs along the mesh’s edges, along x, then {dimension === 'three'
                ? 'y, then z'
                : 'z'}, the mesh having lines through both ends.
        </p>
        <p>In a static field it is the potential of the first over the second.</p>
    {:else if kind.type === 'current'}
        <p>
            Records the total current <code>∮H·dl</code>
            around a rectangle over time, with its spectrum: conduction and displacement current through
            it, {dimension === 'three'
                ? 'along the axis it is flat in, its two ends equal there'
                : 'along y'}.
        </p>
        <p>Its sides lie on the nearest cell centers.</p>
    {:else if kind.type === 'field_monitor'}
        {#if surfaceFields.has(kind.field)}
            <p>
                Records on the surfaces of perfect and lossy metals, or those inside a region, as {dimension ===
                'two'
                    ? 'pieces of the outlines'
                    : 'triangles'} about a cell across, at one frequency or at times.
            </p>
        {:else}
            <p>Records a field over the domain, or a region of it, at one frequency or at times.</p>
        {/if}
    {:else if kind.type === 'far_field'}
        <p>
            The field far away at one frequency, transformed from the tangential fields on a closed
            surface around the structure:
        </p>
        <ul>
            <li>its pattern over every direction,</li>
            <li>the directivity,</li>
            <li>and the gain where ports or sources drive the run.</li>
        </ul>
        <p>
            A plane wave's run gives its bistatic radar cross section{dimension === 'two'
                ? ', per unit length: the scattering width'
                : ''}.
        </p>
        <p>Walls the surface leans on count as mirrors; periodic faces are not supported.</p>
    {:else if kind.type === 'energy_balance'}
        <p>
            Where each run’s power goes over the frequencies of interest: to each port, out through
            each open face without a port, and into each lossy material.
        </p>
        <p>What none of them accounts for is the residual, small in a converged run.</p>
        <p>
            Time-domain solvers add the energies of the whole run, with the work time-varying
            materials do on the field.
        </p>
    {:else if kind.type === 'port_signals'}
        <p>
            Each port mode’s incident and outgoing power waves over time, referred to its reference
            impedance, and their absolute spectra: the Fourier transforms as they are, not divided
            by the excitation’s spectrum.
        </p>
        <p>
            For runs where S-parameters do not hold, such as with diodes, they show DC, harmonics
            and sidebands.
        </p>
    {:else}
        <p>The scattering matrix between ports, over the frequencies of interest.</p>
        <p>Each port it names must be excited by the setup that runs it.</p>
    {/if}
{/snippet}

{#snippet stepHelp()}
    <p>
        {dimension === 'two'
            ? 'The pattern runs around the x–z plane, its angle θ from z towards x.'
            : 'The pattern covers θ from 0 to 180° and φ from 0 to 360°.'}
    </p>
    <p>The step is rounded to divide the circle evenly, at most 90°.</p>
{/snippet}

{#snippet portsSection(target: OutputInfo, chosen: number[] | null)}
    <label class="flex items-center gap-2">
        <input
            type="checkbox"
            checked={chosen == null}
            onchange={(event) =>
                run(() =>
                    patchKind(
                        target,
                        ['ports'],
                        event.currentTarget.checked ? undefined : ports.map((p) => p.id)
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
                                togglePort(target, port.id, event.currentTarget.checked)} />
                        {port.name}
                    </label>
                </li>
            {/each}
        </ul>
    {/if}
{/snippet}

<!-- A region as a table, an axis to a row. With `partial`, the axes it does not span the whole
domain along are marked, as what the monitor records leaves part of the domain out there. -->
{#snippet regionTable(target: OutputInfo, region: RegionExprInfo, partial = false)}
    {@const domain = partial ? domainRanges(details) : null}
    {@const ends = (axis: (typeof axes)[number]) => {
        const [from, to] = [region.min[axis], region.max[axis]];
        return [from ? constant(from.value) : null, to ? constant(to.value) : null];
    }}
    {@const limited = axes.filter((axis) => {
        const span = domain?.[axis];
        const [low, high] = ends(axis);
        if (!span || low === null || high === null) return false;
        const slack = 1e-6 * Math.max(span[1] - span[0], 1e-30);
        return Math.min(low, high) > span[0] + slack || Math.max(low, high) < span[1] - slack;
    })}
    <table class="w-full table-fixed text-xs">
        <thead>
            <tr class="text-muted text-left">
                <th class="w-8 pb-1 font-normal">Axis</th>
                <th class="pr-2 pb-1 font-normal">From, {units.length}</th>
                <th class="pb-1 font-normal">To, {units.length}</th>
            </tr>
        </thead>
        <tbody>
            {#each axes as axis (axis)}
                {@const short = limited.includes(axis)}
                {@const [low, high] = ends(axis)}
                {@const point =
                    (low !== null && low === high) ||
                    (!!region.min[axis] &&
                        region.min[axis]?.expression.trim() ===
                            region.max[axis]?.expression.trim())}
                <tr
                    class="border-line border-t"
                    title={short && domain?.[axis]
                        ? `Less than the domain along ${axis}, which runs from ${formatNumber(domain[axis][0])} to ${formatNumber(domain[axis][1])} ${units.length}`
                        : undefined}>
                    <td class={'py-1 pl-1 font-medium'}>
                        {axis}
                        {#if point}
                            <span
                                class="text-faint block text-[10px] font-normal"
                                title="Equal ends: one plane of nodes along {axis}">
                                point
                            </span>
                        {/if}
                    </td>
                    {#each ['min', 'max'] as const as side (side)}
                        <td class={['py-1', side === 'min' && 'pr-2']}>
                            <ExprInput
                                name="{side === 'min' ? 'From' : 'To'} {axis}"
                                unit={units.length}
                                info={region[side][axis]}
                                commit={(value) =>
                                    patchKind(target, ['region', side, axis], value)} />
                        </td>
                    {/each}
                </tr>
            {/each}
        </tbody>
    </table>
{/snippet}

{#snippet bandSection(target: OutputInfo, band: BandExprInfo | null)}
    <section class="grid gap-3">
        <label class="flex items-center gap-1.5">
            <input
                type="checkbox"
                class="accent-(--c-accent)"
                checked={!!band}
                onchange={(event) =>
                    run(() =>
                        patchKind(
                            target,
                            ['band'],
                            event.currentTarget.checked ? bandDefaults() : undefined
                        )
                    )} />
            <span class="eyebrow">Absolute spectrum</span>
            <Help title="Absolute spectrum">
                <p>
                    The Fourier transform of the recorded signal over a band of its own, not divided
                    by the excitation’s spectrum.
                </p>
                <p>
                    It shows where a time-varying material sends energy, also outside the
                    frequencies of interest.
                </p>
                <p>The mesh is made fine enough for the band’s end.</p>
            </Help>
        </label>
        {#if band}
            <div class="grid grid-cols-2 gap-3">
                <ExprInput
                    label="From"
                    unit={units.frequency}
                    info={band.start}
                    commit={(value) => patchKind(target, ['band', 'start'], value)} />
                <ExprInput
                    label="To"
                    unit={units.frequency}
                    info={band.end}
                    commit={(value) => patchKind(target, ['band', 'end'], value)} />
            </div>
        {/if}
    </section>
{/snippet}

{#snippet conversionSection(target: OutputInfo, conversion: ConversionExprInfo | null)}
    <section class="grid gap-3">
        <label class="flex items-center gap-1.5">
            <input
                type="checkbox"
                class="accent-(--c-accent)"
                checked={!!conversion}
                onchange={(event) =>
                    run(() =>
                        patchKind(
                            target,
                            ['conversion'],
                            event.currentTarget.checked ? conversionDefaults() : undefined
                        )
                    )} />
            <span class="eyebrow">Conversion</span>
            <Help title="Conversion">
                <!-- prettier-ignore -->
                <p>
                    For a material modulated periodically: what leaves at <code>f + n·fm</code>
                    for each unit that comes in at
                    <code>f</code>, per order
                    <code>n</code>, over the frequencies of interest.
                </p>
                <p>The excitation’s band must be narrower than fm, or the orders overlap.</p>
            </Help>
        </label>
        {#if conversion}
            {@const orders = conversion.orders}
            <div class="grid grid-cols-3 gap-3">
                <ExprInput
                    label="Modulation frequency fm"
                    unit={units.frequency}
                    info={conversion.modulation_frequency}
                    commit={(value) =>
                        patchKind(target, ['conversion', 'modulation_frequency'], value)} />
                {#each [['min', 'From order'], ['max', 'To order']] as const as [key, label] (key)}
                    <label class="flex flex-col gap-1">
                        <span class="label">{label}</span>
                        <input
                            type="number"
                            step="1"
                            min="-64"
                            max="64"
                            class="control"
                            value={orders[key]}
                            onchange={(event) =>
                                setOrder(target, orders, key, event.currentTarget.value)} />
                    </label>
                {/each}
            </div>
        {/if}
    </section>
{/snippet}

<div class="flex h-full min-h-0">
    <EntityList
        title="Outputs"
        items={outputs}
        selected={output?.id ?? null}
        select={(id) => select(store.id, 'outputs', id)}
        {remove}
        empty="No outputs: runs record nothing.">
        {#snippet row(entry)}
            <div class="truncate">{entry.name}</div>
            <div class="text-muted truncate text-xs">{summary(entry)}</div>
        {/snippet}
        {#snippet footer()}
            {#each offered.map((type) => [type, types[type]] as const) as [type, label] (type)}
                <button
                    type="button"
                    class="btn btn-secondary btn-sm flex-1 px-1"
                    title="Add {label === 'S-parameters'
                        ? label
                        : label === 'Port signals'
                          ? label.toLowerCase()
                          : `${/^[aeiou]/i.test(label) ? 'an' : 'a'} ${label.toLowerCase()}`}"
                    onclick={() => add(type as OutputType)}>
                    + {shortNames[type as OutputType]}
                </button>
            {/each}
        {/snippet}
    </EntityList>

    <WorkspaceCanvas />

    {#if canvas()}
        <PaneResizer pane="form" />
    {/if}

    <div class={formPane(canvas())} style:width={formWidth(canvas())}>
        {#if output}
            {@const target = output}
            {@const kind = target.kind}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Output name"
                            value={target.name}
                            commit={(name) =>
                                edits.outputs.update(store, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Type
                            <Help title={types[kind.type]}>{@render typeHelp(kind)}</Help>
                        </span>
                        <select
                            class={select_}
                            value={kind.type}
                            onchange={(event) =>
                                run(() =>
                                    edits.outputs.update(store, target.id, {
                                        kind: defaults(event.currentTarget.value as OutputType)
                                    })
                                )}>
                            {#each offered as value (value)}
                                <option {value}>{types[value]}</option>
                            {/each}
                        </select>
                    </label>
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if placeable.has(kind.type)}
                    <ParentField
                        parent={target.parent}
                        commit={(placing) => edits.outputs.update(store, target.id, placing)} />
                {/if}

                {#if kind.type === 'field_probe'}
                    <div class="grid grid-cols-2 gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="label">Field</span>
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
                            <span class="label">Component</span>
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
                    </div>
                    <AnchorField
                        point={kind.position}
                        parent={target.parent}
                        commit={(value) => patchKind(target, ['position'], value)} />
                    <div class="grid gap-3 {columns}">
                        {#each axes as axis (axis)}
                            <ExprInput
                                label="Position {axis}"
                                unit={units.length}
                                info={kind.position[axis]}
                                commit={(value) => patchKind(target, ['position', axis], value)} />
                        {/each}
                    </div>
                    {@render bandSection(target, kind.band ?? null)}
                    {@render conversionSection(target, kind.conversion ?? null)}
                {:else if kind.type === 'voltage'}
                    {#each [['position', 'From'], ['end', 'To']] as const as [side, label] (side)}
                        <AnchorField
                            point={kind[side]}
                            parent={target.parent}
                            label="{label} anchor"
                            commit={(value) => patchKind(target, [side], value)} />
                        {#if !target.gap}
                            <div class="grid gap-3 {columns}">
                                {#each axes as axis (axis)}
                                    <ExprInput
                                        label="{label} {axis}"
                                        unit={units.length}
                                        info={kind[side][axis]}
                                        commit={(value) =>
                                            patchKind(target, [side, axis], value)} />
                                {/each}
                            </div>
                        {/if}
                    {/each}
                    {#if target.gap || (kind.position.anchor?.at && kind.end.anchor?.at)}
                        <label class="flex items-center gap-2">
                            <input
                                type="checkbox"
                                checked={!!target.gap}
                                onchange={(event) => {
                                    const on = event.currentTarget.checked;
                                    run(async () => {
                                        if (on) {
                                            await patchKind(target, ['position'], {
                                                anchor: kind.position.anchor
                                            });
                                            await patchKind(target, ['end'], {
                                                anchor: kind.end.anchor
                                            });
                                        }
                                        await edits.outputs.update(store, target.id, { gap: on });
                                    });
                                }} />
                            <span>Across the gap between the two faces</span>
                        </label>
                    {/if}
                    {@render bandSection(target, kind.band ?? null)}
                    {@render conversionSection(target, kind.conversion ?? null)}
                {:else if kind.type === 'current'}
                    {@const region = kind.region}
                    {@render regionTable(target, region)}
                    {@render bandSection(target, kind.band ?? null)}
                    {@render conversionSection(target, kind.conversion ?? null)}
                {:else if kind.type === 'field_monitor'}
                    <div class="grid grid-cols-2 gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="label">Quantity</span>
                            <select
                                class={select_}
                                value={kind.field}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['field'], event.currentTarget.value)
                                    )}>
                                {#each Object.entries(monitorFields).filter(([value]) => dimension !== 'one' || !surfaceFields.has(value as MonitorField)) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1">
                            <span class="label">Sampling</span>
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
                        <label class="flex flex-col gap-1">
                            <span class="label flex items-center gap-1">
                                Precision
                                <Help title="Precision">
                                    <p>How the values are stored, compressed:</p>
                                    <ul>
                                        <li>f64 exact, about 3× smaller than plain f64;</li>
                                        <li>f32, about 10×;</li>
                                        <li>
                                            16, 12 or 8 bits of each snapshot's peak, about 37×, 60×
                                            and 150×.
                                        </li>
                                    </ul>
                                    <p>They are served as f64 either way.</p>
                                </Help>
                            </span>
                            <select
                                class={select_}
                                value={kind.precision ?? 'single'}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['precision'], event.currentTarget.value)
                                    )}>
                                {#each Object.entries(precisions) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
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
                            <ExprInput
                                label="Start"
                                unit={units.time}
                                info={at.start}
                                commit={(value) => patchKind(target, ['at', 'start'], value)} />
                            {#if at.end}
                                <ExprInput
                                    label="End"
                                    unit={units.time}
                                    info={at.end}
                                    commit={(value) => patchKind(target, ['at', 'end'], value)} />
                            {:else}
                                <div class="flex flex-col gap-1">
                                    <span class="label">End</span>
                                    <span class="text-muted py-1.5 text-sm">
                                        when the run stops
                                    </span>
                                </div>
                            {/if}
                            {#if at.every}
                                <ExprInput
                                    label="Every"
                                    unit="steps"
                                    info={at.every}
                                    commit={(value) => patchKind(target, ['at', 'every'], value)} />
                            {:else}
                                <div class="flex flex-col gap-1">
                                    <span class="label">Every</span>
                                    <span class="text-muted py-1.5 text-sm">automatic</span>
                                </div>
                            {/if}
                        </div>
                        <label class="flex items-center gap-2">
                            <input
                                type="checkbox"
                                checked={at.every == null}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['at', 'every'],
                                            event.currentTarget.checked ? undefined : '1'
                                        )
                                    )} />
                            Automatic spacing
                            <Help title="Automatic spacing">
                                <p>
                                    Snapshots fall on the solver's time steps: every Nth step, or,
                                    left automatic, the most steps apart that still give 20 per
                                    period of the highest frequency of interest.
                                </p>
                                <p>
                                    The setup's mesh preview gives the time step, how often each
                                    monitor takes a snapshot and how much memory it needs; the
                                    result shows the spacing it had.
                                </p>
                            </Help>
                        </label>
                        <label class="flex items-center gap-2">
                            <input
                                type="checkbox"
                                checked={at.end == null}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['at', 'end'],
                                            event.currentTarget.checked ? undefined : '1'
                                        )
                                    )} />
                            Until the run stops
                        </label>
                    {/if}
                    <label class="flex items-center gap-2">
                        <input
                            type="checkbox"
                            checked={kind.region == null}
                            onchange={(event) =>
                                run(() =>
                                    patchKind(
                                        target,
                                        ['region'],
                                        event.currentTarget.checked ? undefined : boxRegion(details)
                                    )
                                )} />
                        {surfaceFields.has(kind.field) ? 'Every conductor' : 'The whole domain'}
                        <Help title="Region">
                            <p>
                                Unchecked, the monitor records a region. Along an axis where the
                                region is thinner than a cell, the nearest node is taken: equal ends
                                along every axis record one point.
                            </p>
                        </Help>
                    </label>
                    {#if kind.region}
                        {@const region = kind.region}
                        {@render regionTable(target, region, true)}
                    {/if}
                {:else if kind.type === 'far_field'}
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Frequency"
                            unit={units.frequency}
                            info={kind.frequency}
                            commit={(value) => patchKind(target, ['frequency'], value)} />
                        {#if kind.step}
                            <ExprInput
                                label="Pattern step"
                                unit="°"
                                info={kind.step}
                                commit={(value) => patchKind(target, ['step'], value)}>
                                {#snippet help()}{@render stepHelp()}{/snippet}
                            </ExprInput>
                        {:else}
                            <div class="flex flex-col gap-1">
                                <span class="label flex items-center gap-1">
                                    Pattern step
                                    <Help title="Pattern step">{@render stepHelp()}</Help>
                                </span>
                                <span class="text-muted py-1.5 text-sm">5°</span>
                            </div>
                        {/if}
                    </div>
                    <label class="flex items-center gap-2">
                        <input
                            type="checkbox"
                            checked={kind.step == null}
                            onchange={(event) =>
                                run(() =>
                                    patchKind(
                                        target,
                                        ['step'],
                                        event.currentTarget.checked ? undefined : '5'
                                    )
                                )} />
                        Default step, 5°
                    </label>
                    <label class="flex items-center gap-2">
                        <input
                            type="checkbox"
                            checked={kind.region == null}
                            onchange={(event) =>
                                run(() =>
                                    patchKind(
                                        target,
                                        ['region'],
                                        event.currentTarget.checked ? undefined : boxRegion(details)
                                    )
                                )} />
                        Automatic surface, one cell inside the open faces
                        <Help title="Surface">
                            <p>
                                Unchecked, the surface runs on the mesh nodes nearest the region's
                                faces, inside the automatic one.
                            </p>
                            <p>
                                It must enclose every source and scatterer; a face on a wall is left
                                to the wall's mirror image.
                            </p>
                        </Help>
                    </label>
                    {#if kind.region}
                        {@const region = kind.region}
                        {@render regionTable(target, region)}
                    {/if}
                {:else if kind.type === 'port_signals'}
                    {@render portsSection(target, kind.ports ?? null)}
                    <section class="grid gap-3">
                        <label class="flex items-center gap-1.5">
                            <input
                                type="checkbox"
                                class="accent-(--c-accent)"
                                checked={!!kind.band}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['band'],
                                            event.currentTarget.checked ? bandDefaults() : undefined
                                        )
                                    )} />
                            <span class="eyebrow">Own band</span>
                            <Help title="Own band">
                                <p>
                                    The spectra over a band of their own instead of the frequencies
                                    of interest.
                                </p>
                                <p>From 0 it holds DC; the mesh is made fine enough for its end.</p>
                            </Help>
                        </label>
                        {#if kind.band}
                            {@const band = kind.band}
                            <div class="grid grid-cols-2 gap-3">
                                <ExprInput
                                    label="From"
                                    unit={units.frequency}
                                    info={band.start}
                                    commit={(value) =>
                                        patchKind(target, ['band', 'start'], value)} />
                                <ExprInput
                                    label="To"
                                    unit={units.frequency}
                                    info={band.end}
                                    commit={(value) => patchKind(target, ['band', 'end'], value)} />
                            </div>
                        {:else}
                            <p class="text-muted text-xs">
                                The spectra cover the frequencies of interest.
                            </p>
                        {/if}
                    </section>
                {:else if kind.type === 's_parameters'}
                    {@render portsSection(target, kind.ports ?? null)}
                    {@render conversionSection(target, kind.conversion ?? null)}
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select an output, or add one.</p>
        {/if}
    </div>
</div>
