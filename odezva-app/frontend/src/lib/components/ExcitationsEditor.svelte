<script lang="ts">
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import Help from './Help.svelte';
    import { formPane, formWidth, workspaceCanvas } from '$lib/state/workspace';
    import PaneResizer from './PaneResizer.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        ExcitationKindExprInfo,
        ExcitationInfo,
        ExcitationKindString,
        Face,
        Axis,
        ExprInfo,
        ModeString,
        PointExprInfo,
        System
    } from '$lib/generated/editor/models';
    import { constant } from '$lib/geometry';
    import {
        angleText,
        faceTangents,
        faces,
        fieldText,
        isSpan,
        modeText,
        systems,
        waveFace,
        waveField
    } from '$lib/excitations';
    import { extent2d } from '$lib/shapes';
    import { extent3d } from '$lib/solids';
    import {
        axesOf,
        middlePoint,
        pathEnd,
        pointText,
        regionAroundMiddle,
        regionText
    } from '$lib/points';
    import { formatNumber, frequencyScale, frequencyUnits, lengthUnits, unitOf } from '$lib/units';
    import TouchstoneFields from './TouchstoneFields.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import EntityList from './EntityList.svelte';
    import HideToggle from './HideToggle.svelte';
    import ExprInput from './ExprInput.svelte';
    import Placement from './Placement.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import FieldImport from './FieldImport.svelte';
    import { peakField } from '$lib/fieldImport';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();

    const details = $derived(store.details!);
    const excitations = $derived(details.excitations);
    const excitation = $derived(excitations.find((entry) => entry.id === selectedId()) ?? null);
    const dimension = $derived(details.domain.dimension);
    const flat = $derived(dimension === 'two');
    const solid = $derived(dimension === 'three');
    const axes = $derived(axesOf(dimension));
    const unit = $derived(lengthUnits[details.units.length]);
    const resistance = $derived(unitOf(details.units, 'resistance'));
    const length = $derived(unitOf(details.units, 'length'));
    const voltage = $derived(unitOf(details.units, 'voltage'));
    const current = $derived(unitOf(details.units, 'current'));
    const inductance = $derived(unitOf(details.units, 'inductance'));
    const capacitance = $derived(unitOf(details.units, 'capacitance'));
    let error = $state<string | null>(null);
    const frequency = $derived({
        scale: frequencyScale[details.units.frequency],
        unit: frequencyUnits[details.units.frequency]
    });
    /** The port whose load becomes a Touchstone block once a file is loaded. */
    let pendingBlock = $state<number | null>(null);

    const typeLabels: Record<ExcitationKindString['type'], string> = {
        waveguide_port: 'Waveguide port',
        discrete_port: 'Discrete port',
        voltage_source: 'Voltage source',
        current_source: 'Current source',
        current_density: 'Current density',
        field_source: 'Field source',
        plane_wave: 'Plane wave'
    };

    const newNames: Record<ExcitationKindString['type'], string> = {
        waveguide_port: 'port',
        discrete_port: 'port',
        voltage_source: 'voltage source',
        current_source: 'current source',
        current_density: 'current density',
        field_source: 'field source',
        plane_wave: 'plane wave'
    };

    const tem = (angle: string): ModeString => ({ type: 'tem', polarization: { angle } });
    /** An eigenmode: of `system` in 2D, without one in 3D. */
    const eigenmode = (number: number, system?: System): ModeString =>
        system ? { type: 'eigenmode', system, number } : { type: 'eigenmode', number };

    function defaults(type: ExcitationKindString['type']): ExcitationKindString {
        if (type === 'waveguide_port') {
            // The first face no port uses yet.
            const used = new Set(
                excitations.flatMap((e) => (e.kind.type === 'waveguide_port' ? [e.kind.face] : []))
            );
            const candidates: Face[] = solid
                ? ['z_min', 'z_max', 'x_min', 'x_max', 'y_min', 'y_max']
                : flat
                  ? ['z_min', 'z_max', 'x_min', 'x_max']
                  : ['z_min', 'z_max'];
            const face = candidates.find((face) => !used.has(face)) ?? 'z_min';
            const mode = solid ? eigenmode(1) : flat ? eigenmode(1, 'te_y') : tem('0');
            return { type, face, modes: [mode] };
        }
        if (type === 'discrete_port') {
            return {
                type,
                position: middlePoint(details),
                end: pathEnd(details),
                modes: [tem('0')]
            };
        }
        if (type === 'field_source') {
            // No fields yet: two samples of nothing, until some are imported.
            return {
                type,
                position: middlePoint(details),
                direction: { theta: '0', phi: '0' },
                data: {
                    start: 0,
                    step: 1e-12,
                    e: [
                        [0, 0],
                        [0, 0]
                    ],
                    h: [
                        [0, 0],
                        [0, 0]
                    ]
                }
            };
        }
        if (type === 'current_density') {
            // 1 mm around the middle, carrying 1 A/m as 1000 A/m².
            return {
                type,
                region: regionAroundMiddle(details, 0.5e-3 / length.scale),
                polarization: { angle: '0' },
                density: '1000'
            };
        }
        if (type === 'voltage_source' || type === 'current_source') {
            const source = {
                position: middlePoint(details),
                end: pathEnd(details),
                polarization: { angle: '0' },
                // 1 mm, 1 V and 1 A in the project's units.
                pitch: formatNumber(1e-3 / length.scale)
            };
            return type === 'voltage_source'
                ? { type, ...source, voltage: formatNumber(1 / voltage.scale) }
                : { type, ...source, current: formatNumber(1 / current.scale) };
        }
        return {
            type,
            direction: { theta: '0', phi: '0' },
            polarization: { angle: '0' },
            amplitude: '1'
        };
    }

    /** Where a discrete port or a source sits: a point, or an edge in 2D. */
    function place(position: PointExprInfo, end: PointExprInfo | null | undefined): string {
        const at = (point: PointExprInfo) => pointText(point, dimension);
        return end ? `${at(position)} to ${at(end)} ${unit}` : `${at(position)} ${unit}`;
    }

    function summary(entry: ExcitationInfo): string {
        const kind = entry.kind;
        const signal = details.signals.find((s) => s.id === entry.signal)?.name ?? '?';
        if (kind.type === 'waveguide_port') {
            const modes = kind.modes.map(modeText);
            const region = kind.region;
            const stretch = !region
                ? ''
                : isSpan(region)
                  ? ` from ${region.start.expression} to ${region.end.expression} ${unit}`
                  : ` over ${faceTangents[kind.face]
                        .map(
                            (axis) =>
                                `${axis} ${region.min[axis]?.expression ?? '?'} to ${region.max[axis]?.expression ?? '?'}`
                        )
                        .join(', ')} ${unit}`;
            return `Waveguide port at ${faces[kind.face]}${stretch}, ${modes.join(' and ')} · ${signal}`;
        }
        if (kind.type === 'discrete_port') {
            const modes = kind.modes.map(modeText);
            const ohms = kind.impedance
                ? `${kind.impedance.expression} ${resistance.symbol}`
                : '50 Ω';
            return `Discrete port at ${place(kind.position, kind.end)}, ${ohms}, ${modes.join(' and ')} · ${signal}`;
        }
        if (kind.type === 'voltage_source' || kind.type === 'current_source') {
            const amplitude =
                kind.type === 'voltage_source'
                    ? `${kind.voltage.expression} ${voltage.symbol}`
                    : `${kind.current.expression} ${current.symbol}`;
            return `${typeLabels[kind.type]} at ${place(kind.position, kind.end)}, ${amplitude}, ${angleText(kind.polarization.angle)} · ${signal}`;
        }
        if (kind.type === 'field_source') {
            const along =
                kind.direction.theta.value.kind === 'value' &&
                Math.cos((kind.direction.theta.value.value * Math.PI) / 180) < 0
                    ? '−z'
                    : '+z';
            return `Field source at ${pointText(kind.position, dimension)} ${unit}, along ${along}, ${kind.data.e.length} samples · ${signal}`;
        }
        if (kind.type === 'current_density') {
            return `Current density ${regionText(kind.region, dimension)} ${unit}, ${kind.density.expression} A/m², ${angleText(kind.polarization.angle)} · ${signal}`;
        }
        const field = waveField(kind);
        const along = waveFace(kind) === 'z_min' ? '+z' : '−z';
        const ellipticity = kind.ellipticity?.value;
        const shape =
            ellipticity?.kind !== 'value' || ellipticity.value === 0
                ? ''
                : Math.abs(ellipticity.value) === 1
                  ? `, ${ellipticity.value > 0 ? 'right' : 'left'} circular`
                  : `, elliptical ${ellipticity.value}`;
        return `Plane wave ${along}${field ? `, ${fieldText(field)}` : ''}${shape} · ${signal}`;
    }

    /**
     * A new mode: in 2D the next number of the first mode's system, in 3D
     * the next number; else perpendicular to the port's first, or 90° when
     * it has no value.
     */
    function nextMode(target: ExcitationInfo): ModeString {
        if (!('modes' in target.kind)) return tem('90');
        const modes = target.kind.modes;
        if ((flat || solid) && target.kind.type === 'waveguide_port') {
            const first = modes[0];
            const system = flat
                ? ((first?.type === 'eigenmode' ? first.system : null) ?? 'te_y')
                : undefined;
            const taken = modes.flatMap((mode) =>
                mode.type === 'eigenmode' && (mode.system ?? undefined) === system
                    ? [mode.number]
                    : []
            );
            return eigenmode(Math.max(0, ...taken) + 1, system);
        }
        const firstMode = modes[0];
        const first = firstMode?.type === 'tem' ? firstMode.polarization.angle.value : undefined;
        const angle = first?.kind === 'value' ? first.value + 90 : 90;
        return tem(String(Number(angle.toFixed(9))));
    }

    function addMode(target: ExcitationInfo) {
        if (!('modes' in target.kind)) return;
        const modes = toSource(target.kind).modes;
        return run(() => patchKind(target, ['modes'], [...modes, nextMode(target)]));
    }

    function removeMode(target: ExcitationInfo, index: number) {
        if (!('modes' in target.kind)) return;
        const modes = toSource(target.kind).modes.filter((_, i) => i !== index);
        return run(() => patchKind(target, ['modes'], modes));
    }

    async function run(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const add = (type: ExcitationKindString['type']) =>
        run(async () => {
            const builtin = details.signals.find((s) => s.builtin) ?? details.signals[0];
            const created = await edits.excitations.create(store, {
                name: freshName(newNames[type], excitations),
                signal: builtin.id,
                kind: defaults(type)
            });
            await select(store.id, 'excitations', created);
        });

    /** Sends the kind with the value at `path` replaced. */
    const patchKind = (target: ExcitationInfo, path: string[], value: unknown) =>
        edits.excitations.update(store, target.id, {
            kind: withValue(toSource(target.kind), path, value) as ExcitationKindString
        });

    /** Gives the port's line a direction, at first the face's normal, or clears it. */
    function setDirection(target: ExcitationInfo, on: boolean) {
        if (target.kind.type !== 'waveguide_port') return;
        const normal = target.kind.face[0];
        const direction = on
            ? Object.fromEntries(['x', 'y', 'z'].map((axis) => [axis, axis === normal ? '1' : '0']))
            : undefined;
        run(() => patchKind(target, ['direction'], direction));
    }

    /** Sets the port's region, along its face, to its whole face, or clears it. */
    function setRegion(target: ExcitationInfo, on: boolean) {
        if (target.kind.type !== 'waveguide_port') return;
        if (!on) return run(() => patchKind(target, ['region'], undefined));
        if (solid) {
            // The face's rectangle, along its two tangent axes.
            const extent = extent3d(details);
            const tangents = faceTangents[target.kind.face];
            const index = { x: 0, y: 1, z: 2 } as const;
            const corner = (side: 'min' | 'max') =>
                Object.fromEntries(
                    tangents.map((axis) => [
                        axis,
                        formatNumber(
                            extent ? extent.outer[side][index[axis]] : side === 'min' ? 0 : 1
                        )
                    ])
                );
            return run(() =>
                patchKind(target, ['region'], { min: corner('min'), max: corner('max') })
            );
        }
        const extent = extent2d(details);
        const alongX = target.kind.face === 'z_min' || target.kind.face === 'z_max';
        const [start, end] = extent ? (alongX ? extent.outer.x : extent.outer.z) : [0, 1];
        return run(() =>
            patchKind(target, ['region'], {
                start: formatNumber(start),
                end: formatNumber(end)
            })
        );
    }

    /** A waveguide port's face along each of its tangent axes (one in 2D): the stretch its
     * region takes, else the domain's. */
    function faceRanges(target: ExcitationInfo): { axis: Axis; range: [number, number] }[] {
        if (target.kind.type !== 'waveguide_port') return [];
        const region = target.kind.region;
        const of = (info: ExprInfo | null | undefined, fallback: number) =>
            (info ? constant(info.value) : null) ?? fallback;
        if (solid) {
            const extent = extent3d(details);
            const index = { x: 0, y: 1, z: 2 } as const;
            return faceTangents[target.kind.face].map((axis) => {
                const [low, high] = extent
                    ? [extent.outer.min[index[axis]], extent.outer.max[index[axis]]]
                    : [0, 1];
                const rectangle = region && !isSpan(region) ? region : null;
                return {
                    axis,
                    range: [of(rectangle?.min[axis], low), of(rectangle?.max[axis], high)]
                };
            });
        }
        const extent = extent2d(details);
        const alongX = target.kind.face === 'z_min' || target.kind.face === 'z_max';
        const [low, high] = extent ? (alongX ? extent.outer.x : extent.outer.z) : [0, 1];
        const span = region && isSpan(region) ? region : null;
        return [{ axis: alongX ? 'x' : 'z', range: [of(span?.start, low), of(span?.end, high)] }];
    }

    /** Gives a port's mode a voltage path, or takes it away: in 2D across the whole face,
     * in 3D from the face's middle out along its first tangent axis. */
    function setVoltage(target: ExcitationInfo, index: number, on: boolean) {
        const at = ['modes', String(index), 'voltage'];
        if (!on) return run(() => patchKind(target, at, undefined));
        const ranges = faceRanges(target);
        const middle = ([low, high]: [number, number]) => (low + high) / 2;
        const point = (pick: (range: [number, number], t: number) => number) =>
            Object.fromEntries(
                ranges.map(({ axis, range }, t) => [axis, formatNumber(pick(range, t))])
            );
        const voltage = flat
            ? { position: point(([low]) => low), end: point(([, high]) => high) }
            : {
                  position: point(middle),
                  end: point((range, t) => (t === 0 ? range[1] : middle(range)))
              };
        return run(() => patchKind(target, at, voltage));
    }

    /** Gives a port's mode a current loop around the face's middle half, or takes it away. */
    function setCurrent(target: ExcitationInfo, index: number, on: boolean) {
        const at = ['modes', String(index), 'current'];
        if (!on) return run(() => patchKind(target, at, undefined));
        const ranges = faceRanges(target);
        const corner = (sign: number) =>
            Object.fromEntries(
                ranges.map(({ axis, range: [low, high] }) => [
                    axis,
                    formatNumber((low + high) / 2 + (sign * (high - low)) / 4)
                ])
            );
        return run(() => patchKind(target, at, { min: corner(-1), max: corner(1) }));
    }

    async function remove(target: ExcitationInfo) {
        await run(async () => {
            await edits.excitations.remove(store, target.id);
            await select(store.id, 'excitations', null);
        });
    }

    const select_ = 'control';
</script>

{#snippet typeHelp(kind: ExcitationKindExprInfo)}
    {#if kind.type === 'waveguide_port'}
        <p>
            A waveguide port at a domain face launches {flat || solid
                ? 'modes of the guide that crosses it'
                : 'the modes of the line beyond it'} and records the waves that come back, for S-parameters.
        </p>
        {#if flat}
            <p>
                Its modes are solved along the face, numbered from 1 by falling effective index in
                each system: E along y, or E in the plane.
            </p>
        {:else if solid}
            <p>
                Its modes are solved on the face, numbered from 1 by falling effective index; a TEM
                mode takes the combination of mode 1's degenerate set whose E points along its
                angle.
            </p>
        {:else}
            <p>A mode is a TEM wave whose E points at the polarization angle from x towards y.</p>
        {/if}
        <ul>
            <li>
                Each mode is driven in a run of its own{flat
                    ? ', carries 1 W per meter of y,'
                    : solid
                      ? ', carries 1 W,'
                      : ''} and has its own row and column in the S-matrix.
            </li>
            {#if flat || solid}
                <li>A region lets several ports share a face; the face must be open.</li>
            {:else}
                <li>Modes on one face must be perpendicular.</li>
            {/if}
        </ul>
    {:else if kind.type === 'discrete_port'}
        <p>
            A discrete port is a source in series with its impedance inside the domain. It drives
            the structure and receives from it, and its S-parameters are referred to its impedance.
        </p>
        <p>
            In 1D it is a sheet across the domain at z, the same for every polarization; each mode
            drives E at its polarization angle. A port in an empty line sees the two halves in
            parallel, η₀/2 ≈ 188 Ω.
        </p>
    {:else if kind.type === 'voltage_source'}
        <p>
            An ideal voltage source inside the domain drives its voltage along the polarization
            angle, the signal scaled to it.
        </p>
        <ul>
            <li>It is not a port and has no S-parameters.</li>
            <li>While another excitation drives, it is a short along its polarization.</li>
            <!-- prettier-ignore -->
            <li>
                In 1D it is a sheet: a square array of sources of the pitch, each across a gap of
                the pitch, so it holds <code>E = V/p</code>.
            </li>
        </ul>
    {:else if kind.type === 'current_source'}
        <p>
            An ideal current source inside the domain drives its current along the polarization
            angle, the signal scaled to it.
        </p>
        <ul>
            <li>It is not a port and has no S-parameters.</li>
            <li>While another excitation drives, it is open.</li>
            <!-- prettier-ignore -->
            <li>
                In 1D it is a sheet: a square array of sources of the pitch, so it carries a surface
                current <code>I/p</code>.
            </li>
        </ul>
    {:else if kind.type === 'field_source'}
        <!-- prettier-ignore -->
        <p>
            Fields recorded elsewhere, imported onto a plane: it launches the wave they carry along
            its direction, <code>(E + η H × direction)/2</code>, so a recorded wave goes on as it did.
        </p>
        <ul>
            <li>The data holds the tangential E and H over time, in SI.</li>
            <li>
                The signal is only what spectra are referred to: the signal the fields were recorded
                with.
            </li>
            <li>
                The material around the plane must be constant, linear, non-dispersive and
                isotropic.
            </li>
        </ul>
    {:else if kind.type === 'current_density'}
        <p>
            An impressed current density J over a region inside the domain, along the polarization
            angle, the signal scaled to it.
        </p>
        <ul>
            <!-- prettier-ignore -->
            <li>
                J is in A/m² and may vary with <code>$x</code>,
                <code>$y</code>
                and
                <code>$z</code>, but not in time: the signal gives its time.
            </li>
            <li>It is not a port; while another excitation drives, it is not there.</li>
            <li>
                In 1D the region is a slab, and a thin one carries the surface current J·thickness.
            </li>
        </ul>
    {:else if kind.type === 'plane_wave'}
        <p>
            A plane wave enters through the face it travels away from, with the signal scaled to the
            amplitude.
        </p>
        <ul>
            <li>θ is measured from +z and φ from +x.</li>
            <li>ψ turns E from θ̂ towards φ̂.</li>
            <li>In 1D, θ is 0 (along +z) or 180 (along −z).</li>
        </ul>
    {/if}
{/snippet}

<div class="flex h-full min-h-0">
    <EntityList
        title="Excitations"
        items={excitations}
        selected={excitation?.id ?? null}
        select={(id) => select(store.id, 'excitations', id)}
        {remove}
        empty="No excitations: runs have nothing to drive them.">
        {#snippet row(entry)}
            <div class="group">
                <div class="flex items-center gap-2">
                    <span class="truncate">{entry.name}</span>
                    <span class="ml-auto flex shrink-0">
                        <HideToggle projectId={store.id} entry="excitations/{entry.id}" />
                    </span>
                </div>
                <div class="text-muted truncate text-xs">{summary(entry)}</div>
            </div>
        {/snippet}
        {#snippet footer()}
            <select
                class="control flex-1"
                aria-label="Add an excitation"
                value=""
                onchange={(event) => {
                    const type = event.currentTarget.value as ExcitationKindString['type'];
                    event.currentTarget.value = '';
                    if (type) void add(type);
                }}>
                <option value="" disabled>+ Add…</option>
                {#each Object.entries(typeLabels) as [value, label] (value)}
                    <option {value}>{label}</option>
                {/each}
            </select>
        {/snippet}
    </EntityList>

    <WorkspaceCanvas />

    {#if canvas()}
        <PaneResizer pane="form" />
    {/if}

    <div class={formPane(canvas())} style:width={formWidth(canvas())}>
        {#if excitation}
            {@const target = excitation}
            {@const kind = target.kind}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Excitation name"
                            value={target.name}
                            commit={(name) =>
                                edits.excitations.update(store, target.id, {
                                    name: name.trim()
                                })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Type
                            <Help title={typeLabels[kind.type]}>{@render typeHelp(kind)}</Help>
                        </span>
                        <select
                            class={select_}
                            value={kind.type}
                            onchange={(event) =>
                                run(() =>
                                    edits.excitations.update(store, target.id, {
                                        kind: defaults(
                                            event.currentTarget
                                                .value as ExcitationKindString['type']
                                        )
                                    })
                                )}>
                            {#each Object.entries(typeLabels) as [value, label] (value)}
                                <option {value}>{label}</option>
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

                <label class="flex flex-col gap-1">
                    <span class="label">Signal</span>
                    <select
                        class={select_}
                        value={target.signal}
                        onchange={(event) =>
                            run(() =>
                                edits.excitations.update(store, target.id, {
                                    signal: Number(event.currentTarget.value)
                                })
                            )}>
                        {#each details.signals as signal (signal.id)}
                            <option value={signal.id}>{signal.name}</option>
                        {/each}
                    </select>
                </label>

                {#if kind.type === 'waveguide_port' || kind.type === 'discrete_port'}
                    {#if kind.type === 'waveguide_port'}
                        <div class="grid grid-cols-2 gap-3">
                            <label class="flex flex-col gap-1">
                                <span class="label">Face</span>
                                <select
                                    class={select_}
                                    value={kind.face}
                                    onchange={(event) =>
                                        run(() =>
                                            patchKind(target, ['face'], event.currentTarget.value)
                                        )}>
                                    {#each Object.entries(faces) as [value, label] (value)}
                                        <option {value}>{label}</option>
                                    {/each}
                                </select>
                            </label>
                            {#if dimension === 'one' || kind.reference_impedance || kind.modes.every((mode) => mode.voltage || mode.current)}
                                <OptionalExpr
                                    label="Reference impedance"
                                    unit={resistance.symbol}
                                    info={kind.reference_impedance}
                                    fallback={dimension === 'one'
                                        ? "The port medium's wave impedance"
                                        : 'Each mode’s line impedance'}
                                    initial={formatNumber(50 / resistance.scale)}
                                    commit={(value) =>
                                        patchKind(target, ['reference_impedance'], value)} />
                            {:else}
                                <div class="flex flex-col gap-1">
                                    <span class="label flex items-center gap-1">
                                        Reference impedance
                                        <Help title="Reference impedance">
                                            <p>
                                                Without one, each mode is referred to its unit
                                                power. Give every mode a voltage path{solid
                                                    ? ' or current loop'
                                                    : ''} to refer it to an impedance.
                                            </p>
                                        </Help>
                                    </span>
                                </div>
                            {/if}
                            <OptionalExpr
                                label="Reference plane"
                                {unit}
                                info={kind.reference_plane}
                                fallback="At the face"
                                initial="0"
                                commit={(value) => patchKind(target, ['reference_plane'], value)}>
                                {#snippet help()}
                                    <p>
                                        How far out from the face the S-parameters are referred to,
                                        as if the line went on: positive outward, negative into the
                                        domain.
                                    </p>
                                    <p>
                                        Only their phases change{flat || solid
                                            ? ', by each mode’s own propagation constant'
                                            : ''}.
                                    </p>
                                {/snippet}
                            </OptionalExpr>
                        </div>
                        {#if solid}
                            <label class="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    checked={!!kind.direction}
                                    onchange={(event) =>
                                        setDirection(target, event.currentTarget.checked)} />
                                <span>The line crosses the face at a slant</span>
                                <Help title="A slanted line">
                                    <p>
                                        The way the line runs, any length, either sign, up to 60°
                                        off the face's normal.
                                    </p>
                                    <p>
                                        The port solves its modes across the line, and the reference
                                        plane lies across it too.
                                    </p>
                                </Help>
                            </label>
                            {#if kind.direction}
                                {@const direction = kind.direction}
                                <div class="grid grid-cols-3 gap-3">
                                    {#each ['x', 'y', 'z'] as const as axis (axis)}
                                        <ExprInput
                                            label="Along {axis}"
                                            info={direction[axis]}
                                            commit={(value) =>
                                                patchKind(target, ['direction', axis], value)} />
                                    {/each}
                                </div>
                            {/if}
                        {/if}
                        {#if flat}
                            {@const axis =
                                kind.face === 'z_min' || kind.face === 'z_max' ? 'x' : 'z'}
                            <label class="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    checked={!kind.region}
                                    onchange={(event) =>
                                        setRegion(target, !event.currentTarget.checked)} />
                                <span>The whole face</span>
                                <Help title="Part of the face">
                                    <p>
                                        Unchecked, the port takes a stretch of its face, with
                                        electric walls at its ends: its modes should have died out
                                        before them.
                                    </p>
                                    <p>
                                        Ports on one face may not overlap; the rest of the face
                                        stays open.
                                    </p>
                                </Help>
                            </label>
                            {#if kind.region && isSpan(kind.region)}
                                {@const region = kind.region}
                                <div class="grid grid-cols-2 gap-3">
                                    <ExprInput
                                        label="From {axis}"
                                        {unit}
                                        info={region.start}
                                        commit={(value) =>
                                            patchKind(target, ['region', 'start'], value)} />
                                    <ExprInput
                                        label="To {axis}"
                                        {unit}
                                        info={region.end}
                                        commit={(value) =>
                                            patchKind(target, ['region', 'end'], value)} />
                                </div>
                            {/if}
                        {:else if solid}
                            <label class="flex items-center gap-2">
                                <input
                                    type="checkbox"
                                    checked={!kind.region}
                                    onchange={(event) =>
                                        setRegion(target, !event.currentTarget.checked)} />
                                <span>The whole face</span>
                                <Help title="Part of the face">
                                    <p>
                                        Unchecked, the port takes a rectangle of its face, with
                                        electric walls around it: its modes should have died out
                                        before them.
                                    </p>
                                    <p>
                                        Ports on one face may not overlap; the rest of the face
                                        stays open.
                                    </p>
                                </Help>
                            </label>
                            {#if kind.region && !isSpan(kind.region)}
                                {@const region = kind.region}
                                <div class="grid grid-cols-2 gap-3">
                                    {#each faceTangents[kind.face] as axis (axis)}
                                        {#each ['min', 'max'] as const as side (side)}
                                            {#if region[side][axis]}
                                                <ExprInput
                                                    label="{side === 'min' ? 'From' : 'To'} {axis}"
                                                    {unit}
                                                    info={region[side][axis]!}
                                                    commit={(value) =>
                                                        patchKind(
                                                            target,
                                                            ['region', side, axis],
                                                            value
                                                        )} />
                                            {/if}
                                        {/each}
                                    {/each}
                                </div>
                            {/if}
                        {/if}
                    {:else}
                        <Placement
                            {dimension}
                            {unit}
                            position={kind.position}
                            end={kind.end}
                            commitPosition={(value) => patchKind(target, ['position'], value)}
                            commitEnd={(value) => patchKind(target, ['end'], value ?? undefined)}
                            parent={target.parent}
                            gap={target.gap}
                            commitPlacing={(placing) =>
                                edits.excitations.update(store, target.id, placing)} />
                        <div class="grid grid-cols-2 gap-3">
                            <OptionalExpr
                                label="Impedance"
                                unit={resistance.symbol}
                                info={kind.impedance}
                                fallback="50 Ω"
                                initial={formatNumber(50 / resistance.scale)}
                                commit={(value) => patchKind(target, ['impedance'], value)} />
                        </div>
                        {@const load = kind.load?.circuit}
                        <section class="grid gap-2">
                            <div class="flex items-center gap-3">
                                <h3 class="font-semibold">Load</h3>
                                <Help title="Load">
                                    <p>
                                        The device the port feeds, such as a chip, whose impedance
                                        changes with frequency: 15 Ω in series with 1.3 pF is about
                                        15 − j141 Ω at 866 MHz.
                                    </p>
                                    <p>
                                        The run drives through the port's impedance. S-parameter
                                        views and goals are then referred to the load as power
                                        waves, zero at the conjugate match, which for a linear
                                        structure is what driving through the load would give.
                                    </p>
                                    <p>
                                        A Touchstone block is the device's measured or simulated
                                        one-port, fitted as an element's is.
                                    </p>
                                </Help>
                                <select
                                    class="control w-52"
                                    aria-label="Load of {target.name}"
                                    value={pendingBlock === target.id
                                        ? 'touchstone'
                                        : load?.type === 'rlc'
                                          ? load.topology
                                          : (load?.type ?? 'none')}
                                    disabled={load != null &&
                                        load.type !== 'rlc' &&
                                        load.type !== 'touchstone'}
                                    onchange={(event) => {
                                        const topology = event.currentTarget.value;
                                        if (topology === 'touchstone') {
                                            pendingBlock = target.id;
                                            return;
                                        }
                                        pendingBlock = null;
                                        const circuit =
                                            load?.type === 'rlc'
                                                ? toSource(load)
                                                : { resistance: '15', capacitance: '1' };
                                        patchKind(
                                            target,
                                            ['load'],
                                            topology === 'none'
                                                ? undefined
                                                : { circuit: { ...circuit, type: 'rlc', topology } }
                                        );
                                    }}>
                                    <option value="none">None</option>
                                    <option value="series">Series R, L and C</option>
                                    <option value="parallel">Parallel R, L and C</option>
                                    <option value="touchstone">Touchstone block</option>
                                    {#if load != null && load.type !== 'rlc' && load.type !== 'touchstone'}
                                        <option value={load.type}>{load.type}</option>
                                    {/if}
                                </select>
                            </div>
                            {#if load?.type === 'rlc'}
                                <div class="grid grid-cols-3 gap-3">
                                    {#each [['resistance', 'R', resistance], ['inductance', 'L', inductance], ['capacitance', 'C', capacitance]] as const as [field, letter, quantity] (field)}
                                        <OptionalExpr
                                            label={letter}
                                            unit={quantity.symbol}
                                            info={load[field]}
                                            fallback={load.topology === 'series' ? 'short' : 'open'}
                                            initial="1"
                                            commit={(value) =>
                                                patchKind(
                                                    target,
                                                    ['load', 'circuit', field],
                                                    value
                                                )} />
                                    {/each}
                                </div>
                            {:else if load?.type === 'touchstone' || pendingBlock === target.id}
                                <TouchstoneFields
                                    block={load?.type === 'touchstone' ? load : null}
                                    {frequency}
                                    waiting="The load stays as it is until a file is loaded."
                                    commit={(circuit) =>
                                        run(async () => {
                                            await patchKind(target, ['load'], { circuit });
                                            pendingBlock = null;
                                        })} />
                            {/if}
                        </section>
                    {/if}
                    <section class="grid gap-2">
                        <div class="flex items-center justify-between">
                            <div class="flex items-center gap-1.5">
                                <h3 class="font-semibold">Modes</h3>
                                {#if kind.type === 'waveguide_port' && (flat || solid)}
                                    <Help title="Line impedance of a mode">
                                        <p>
                                            A voltage path{solid ? ', a current loop or both' : ''} give
                                            a mode its line impedance at each frequency{flat
                                                ? ', for 1 m of y'
                                                : ''}:
                                        </p>
                                        <ul>
                                            <li>
                                                <code>|V|²/2P</code>
                                                from a path
                                            </li>
                                            {#if solid}
                                                <li>
                                                    <code>2P/|I|²</code>
                                                    from a loop
                                                </li>
                                                <li>
                                                    <code>V/I</code>
                                                    from both
                                                </li>
                                            {/if}
                                        </ul>
                                        <p>
                                            Its S-parameters are then referred to it, or to the
                                            reference impedance.
                                        </p>
                                        <p>
                                            Run the path from the signal conductor to ground: it
                                            fixes the mode’s sign.{solid
                                                ? ' The loop goes around the signal conductor; its current flows into the domain.'
                                                : ''}
                                        </p>
                                    </Help>
                                {/if}
                            </div>
                            <button
                                type="button"
                                class="btn btn-secondary btn-sm"
                                onclick={() => addMode(target)}>
                                + Mode
                            </button>
                        </div>
                        {#each kind.modes as mode, index (index)}
                            <div class="flex items-end gap-3">
                                <span class="text-muted w-16 pb-2">Mode {index + 1}</span>
                                {#if solid && kind.type === 'waveguide_port'}
                                    <label class="flex w-32 flex-col gap-1">
                                        <span class="label">Kind</span>
                                        <select
                                            class={select_}
                                            value={mode.type}
                                            onchange={(event) =>
                                                run(() =>
                                                    patchKind(
                                                        target,
                                                        ['modes', String(index)],
                                                        event.currentTarget.value === 'tem'
                                                            ? tem('0')
                                                            : eigenmode(1)
                                                    )
                                                )}>
                                            <option value="eigenmode">Eigenmode</option>
                                            <option value="tem">TEM</option>
                                        </select>
                                    </label>
                                {/if}
                                {#if mode.type === 'tem'}
                                    <div class="flex-1">
                                        <ExprInput
                                            label="TEM, polarization angle"
                                            unit="°"
                                            info={mode.polarization.angle}
                                            commit={(value) =>
                                                patchKind(
                                                    target,
                                                    [
                                                        'modes',
                                                        String(index),
                                                        'polarization',
                                                        'angle'
                                                    ],
                                                    value
                                                )} />
                                    </div>
                                {:else}
                                    {#if flat}
                                        <label class="flex flex-1 flex-col gap-1">
                                            <span class="label">System</span>
                                            <select
                                                class={select_}
                                                value={mode.system}
                                                onchange={(event) =>
                                                    run(() =>
                                                        patchKind(
                                                            target,
                                                            ['modes', String(index), 'system'],
                                                            event.currentTarget.value
                                                        )
                                                    )}>
                                                {#each Object.entries(systems) as [value, label] (value)}
                                                    <option {value}>{label}</option>
                                                {/each}
                                            </select>
                                        </label>
                                    {:else}
                                        <span class="flex-1"></span>
                                    {/if}
                                    <label class="flex w-28 flex-col gap-1">
                                        <span class="label">Number</span>
                                        <input
                                            class="control tabular-nums"
                                            type="number"
                                            min="1"
                                            step="1"
                                            value={mode.number}
                                            onchange={(event) => {
                                                const number = Math.round(
                                                    Number(event.currentTarget.value)
                                                );
                                                if (number >= 1)
                                                    void run(() =>
                                                        patchKind(
                                                            target,
                                                            ['modes', String(index), 'number'],
                                                            number
                                                        )
                                                    );
                                            }} />
                                    </label>
                                {/if}
                                <button
                                    type="button"
                                    aria-label="Remove mode"
                                    class="text-danger hover:bg-danger-soft rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                                    disabled={kind.modes.length === 1}
                                    title={kind.modes.length === 1
                                        ? 'A port needs at least one mode'
                                        : undefined}
                                    onclick={() => removeMode(target, index)}>
                                    <Icon icon={trash} class="size-4" />
                                </button>
                            </div>
                            {#if kind.type === 'waveguide_port' && (flat || solid)}
                                {@const pathless =
                                    flat && mode.type === 'eigenmode' && mode.system === 'te_y'}
                                <div class="ml-19 grid gap-2">
                                    <label class="flex items-center gap-2">
                                        <input
                                            type="checkbox"
                                            checked={!!mode.voltage}
                                            disabled={pathless && !mode.voltage}
                                            onchange={(event) =>
                                                setVoltage(
                                                    target,
                                                    index,
                                                    event.currentTarget.checked
                                                )} />
                                        <span>
                                            Voltage path{pathless
                                                ? ': none for E along y, which has no voltage in the plane'
                                                : ''}
                                        </span>
                                    </label>
                                    {#if mode.voltage}
                                        {@const path = mode.voltage}
                                        <div class="grid grid-cols-2 gap-3">
                                            {#each ['position', 'end'] as const as end (end)}
                                                {#each faceRanges(target) as { axis } (axis)}
                                                    {#if path[end][axis]}
                                                        <ExprInput
                                                            label="{end === 'position'
                                                                ? 'From'
                                                                : 'To'} {axis}"
                                                            {unit}
                                                            info={path[end][axis]!}
                                                            commit={(value) =>
                                                                patchKind(
                                                                    target,
                                                                    [
                                                                        'modes',
                                                                        String(index),
                                                                        'voltage',
                                                                        end,
                                                                        axis
                                                                    ],
                                                                    value
                                                                )} />
                                                    {/if}
                                                {/each}
                                            {/each}
                                        </div>
                                    {/if}
                                    {#if solid}
                                        <label class="flex items-center gap-2">
                                            <input
                                                type="checkbox"
                                                checked={!!mode.current}
                                                onchange={(event) =>
                                                    setCurrent(
                                                        target,
                                                        index,
                                                        event.currentTarget.checked
                                                    )} />
                                            <span>Current loop</span>
                                        </label>
                                        {#if mode.current}
                                            {@const loop = mode.current}
                                            <div class="grid grid-cols-2 gap-3">
                                                {#each faceRanges(target) as { axis } (axis)}
                                                    {#each ['min', 'max'] as const as side (side)}
                                                        {#if loop[side][axis]}
                                                            <ExprInput
                                                                label="{side === 'min'
                                                                    ? 'From'
                                                                    : 'To'} {axis}"
                                                                {unit}
                                                                info={loop[side][axis]!}
                                                                commit={(value) =>
                                                                    patchKind(
                                                                        target,
                                                                        [
                                                                            'modes',
                                                                            String(index),
                                                                            'current',
                                                                            side,
                                                                            axis
                                                                        ],
                                                                        value
                                                                    )} />
                                                        {/if}
                                                    {/each}
                                                {/each}
                                            </div>
                                        {/if}
                                    {/if}
                                </div>
                            {/if}
                        {/each}
                    </section>
                {:else if kind.type === 'voltage_source' || kind.type === 'current_source'}
                    <Placement
                        {dimension}
                        {unit}
                        position={kind.position}
                        end={kind.end}
                        commitPosition={(value) => patchKind(target, ['position'], value)}
                        commitEnd={(value) => patchKind(target, ['end'], value ?? undefined)}
                        parent={target.parent}
                        gap={target.gap}
                        commitPlacing={(placing) =>
                            edits.excitations.update(store, target.id, placing)} />
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Polarization angle"
                            unit="°"
                            info={kind.polarization.angle}
                            commit={(value) =>
                                patchKind(target, ['polarization', 'angle'], value)} />
                        <ExprInput
                            label="Pitch"
                            {unit}
                            info={kind.pitch}
                            commit={(value) => patchKind(target, ['pitch'], value)} />
                        {#if kind.type === 'voltage_source'}
                            <ExprInput
                                label="Voltage"
                                unit={voltage.symbol}
                                info={kind.voltage}
                                commit={(value) => patchKind(target, ['voltage'], value)} />
                        {:else}
                            <ExprInput
                                label="Current"
                                unit={current.symbol}
                                info={kind.current}
                                commit={(value) => patchKind(target, ['current'], value)} />
                        {/if}
                    </div>
                {:else if kind.type === 'field_source'}
                    {@const data = kind.data}
                    {@const seconds = unitOf(details.units, 'time')}
                    <div class="grid gap-3 {axes.length === 3 ? 'grid-cols-3' : 'grid-cols-2'}">
                        {#each axes as axis (axis)}
                            <ExprInput
                                label={axis}
                                {unit}
                                info={kind.position[axis]!}
                                commit={(value) => patchKind(target, ['position', axis], value)} />
                        {/each}
                        <label class="grid gap-1">
                            <span class="label">Launches along</span>
                            <select
                                class="control"
                                value={kind.direction.theta.value.kind === 'value' &&
                                Math.cos((kind.direction.theta.value.value * Math.PI) / 180) < 0
                                    ? '180'
                                    : '0'}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['direction', 'theta'],
                                            event.currentTarget.value
                                        )
                                    )}>
                                <option value="0">+z</option>
                                <option value="180">−z</option>
                            </select>
                        </label>
                    </div>
                    <p>
                        {data.e.length} samples every {formatNumber(data.step / seconds.scale)}
                        {seconds.symbol} from {formatNumber(data.start / seconds.scale)}
                        {seconds.symbol}; |E| peaks at {formatNumber(peakField(data))} V/m.
                    </p>
                    <FieldImport
                        {store}
                        z={kind.position.z?.value.kind === 'value'
                            ? kind.position.z.value.value
                            : null}
                        commit={(imported) => run(() => patchKind(target, ['data'], imported))} />
                {:else if kind.type === 'current_density'}
                    {@const region = kind.region}
                    <div class="grid gap-3 {axes.length === 3 ? 'grid-cols-3' : 'grid-cols-2'}">
                        {#each ['min', 'max'] as const as side (side)}
                            {#each axes as axis (axis)}
                                <ExprInput
                                    label="{side === 'min' ? 'From' : 'To'} {axis}"
                                    {unit}
                                    info={region[side][axis]!}
                                    commit={(value) =>
                                        patchKind(target, ['region', side, axis], value)} />
                            {/each}
                        {/each}
                    </div>
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Polarization angle"
                            unit="°"
                            info={kind.polarization.angle}
                            commit={(value) =>
                                patchKind(target, ['polarization', 'angle'], value)} />
                        <ExprInput
                            label="Current density J"
                            unit="A/m²"
                            info={kind.density}
                            commit={(value) => patchKind(target, ['density'], value)} />
                    </div>
                {:else}
                    {@const field = waveField(kind)}
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Direction θ"
                            unit="°"
                            info={kind.direction.theta}
                            commit={(value) => patchKind(target, ['direction', 'theta'], value)} />
                        <ExprInput
                            label="Direction φ"
                            unit="°"
                            info={kind.direction.phi}
                            commit={(value) => patchKind(target, ['direction', 'phi'], value)} />
                        <ExprInput
                            label="Polarization ψ"
                            unit="°"
                            info={kind.polarization.angle}
                            commit={(value) =>
                                patchKind(target, ['polarization', 'angle'], value)} />
                        <ExprInput
                            label="Amplitude"
                            unit={unitOf(details.units, 'electric_field').symbol}
                            info={kind.amplitude}
                            commit={(value) => patchKind(target, ['amplitude'], value)} />
                        <OptionalExpr
                            label="Ellipticity"
                            unit=""
                            info={kind.ellipticity}
                            fallback="Linear"
                            initial="1"
                            commit={(value) => patchKind(target, ['ellipticity'], value)}>
                            {#snippet help()}
                                <p>
                                    The minor axis over the major one, −1 to 1: 0 is linear, ±1
                                    circular, positive turning E right-handed about the direction of
                                    travel.
                                </p>
                                <p>
                                    The minor axis is a quarter period late at the reference
                                    frequency, so the wave is exactly elliptical there.
                                </p>
                            {/snippet}
                        </OptionalExpr>
                        {#if kind.ellipticity}
                            <OptionalExpr
                                label="Reference frequency"
                                unit={unitOf(details.units, 'frequency').symbol}
                                info={kind.reference_frequency}
                                fallback="Middle of the frequencies of interest"
                                initial={details.frequencies_of_interest.end.expression}
                                commit={(value) =>
                                    patchKind(target, ['reference_frequency'], value)} />
                        {/if}
                    </div>
                    {#if field}
                        <p class="text-muted text-xs tabular-nums">
                            E points along ({field
                                .map((value) => Number(value.toFixed(4)))
                                .join(', ')}).
                        </p>
                    {/if}
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">
                Select an excitation, or add a port, a source or a plane wave.
            </p>
        {/if}
    </div>
</div>
