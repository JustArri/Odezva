<script lang="ts">
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formPane, formWidth, workspaceCanvas } from '$lib/state/workspace';
    import PaneResizer from './PaneResizer.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        CircuitString,
        DiodeBiasString,
        DiodeExprInfo,
        DiodeString,
        ElementInfo,
        ElementPatch,
        Topology
    } from '$lib/generated/editor/models';
    import { middlePoint, pathEnd, pointText } from '$lib/points';
    import { parseTouchstone } from '$lib/touchstoneImport';
    import { freshName } from '$lib/materials';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { toSource } from '$lib/source';
    import {
        capacitanceUnits,
        formatNumber,
        frequencyScale,
        frequencyUnits,
        inductanceUnits,
        lengthUnits,
        timeUnits,
        unitOf,
        type UnitKey
    } from '$lib/units';
    import CircuitEditor from './CircuitEditor.svelte';
    import EntityList from './EntityList.svelte';
    import HideToggle from './HideToggle.svelte';
    import ExprInput from './ExprInput.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import Placement from './Placement.svelte';
    import UnitSymbol from './UnitSymbol.svelte';
    import TextCell from './TextCell.svelte';
    import Help from './Help.svelte';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();

    const details = $derived(store.details!);
    const dimension = $derived(details.domain.dimension);
    const elements = $derived(details.elements);
    const element = $derived(elements.find((entry) => entry.id === selectedId()) ?? null);
    const units = $derived({
        length: lengthUnits[details.units.length],
        inductance: inductanceUnits[details.units.inductance ?? 'nH'],
        capacitance: capacitanceUnits[details.units.capacitance ?? 'pF'],
        resistance: unitOf(details.units, 'resistance').symbol,
        voltage: unitOf(details.units, 'voltage').symbol,
        current: unitOf(details.units, 'current').symbol,
        conductance: unitOf(details.units, 'conductance').symbol,
        time: timeUnits[details.units.time]
    });
    const scale = (key: UnitKey) => unitOf(details.units, key).scale;
    let error = $state<string | null>(null);

    const parts = ['resistance', 'inductance', 'capacitance'] as const;
    type Part = (typeof parts)[number];

    async function attempt(action: () => Promise<unknown>) {
        error = null;
        try {
            await action();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function add() {
        return attempt(async () => {
            const id = await edits.elements.create(store, {
                name: freshName('element', elements),
                position: middlePoint(details),
                end: pathEnd(details),
                circuit: { type: 'rlc', topology: 'parallel', resistance: '50' }
            });
            await select(store.id, 'elements', id);
        });
    }

    const patch = (id: number, fields: ElementPatch) => edits.elements.update(store, id, fields);

    /** The RLC circuit with one part changed, `undefined` removing it. */
    function circuitWith(
        target: ElementInfo,
        changes: Partial<Record<Part, string | undefined>> & { topology?: Topology }
    ): CircuitString {
        const circuit = { ...(toSource(target.circuit) as CircuitString), ...changes };
        for (const part of parts) {
            if ((circuit as Record<string, unknown>)[part] === undefined) {
                delete (circuit as Record<string, unknown>)[part];
            }
        }
        return circuit;
    }

    type DiodeParameter = Exclude<keyof DiodeString, 'angle' | 'pitch' | 'bias'>;

    /**
     * A diode's optional parameters: label, symbol as base and subscript,
     * unit, SPICE's default and a value to start from.
     */
    const diodeParameters = $derived<
        [DiodeParameter, string, [string, string], string, string, string][]
    >([
        [
            'saturation_current',
            'Saturation current',
            ['I', 'S'],
            units.current,
            '1e-14 A',
            formatNumber(1e-14 / scale('current'))
        ],
        ['emission_coefficient', 'Emission coefficient', ['N', ''], '', '1', '1'],
        ['series_resistance', 'Series resistance', ['R', 'S'], units.resistance, '0 Ω', '1'],
        [
            'junction_capacitance',
            'Junction capacitance',
            ['C', 'J0'],
            units.capacitance,
            `0 ${units.capacitance}`,
            '0.1'
        ],
        [
            'junction_potential',
            'Junction potential',
            ['V', 'J'],
            units.voltage,
            '1 V',
            formatNumber(1 / scale('voltage'))
        ],
        ['grading_coefficient', 'Grading coefficient', ['M', ''], '', '0.5', '0.5'],
        ['depletion_coefficient', 'Depletion coefficient', ['F', 'C'], '', '0.5', '0.5'],
        ['transit_time', 'Transit time', ['τ', 'T'], units.time, `0 ${units.time}`, '0'],
        [
            'breakdown_voltage',
            'Breakdown voltage',
            ['V', 'BR'],
            units.voltage,
            'No breakdown',
            formatNumber(10 / scale('voltage'))
        ],
        [
            'breakdown_current',
            'Breakdown current',
            ['I', 'BR'],
            units.current,
            '1e-3 A',
            formatNumber(1e-3 / scale('current'))
        ],
        ['temperature', 'Temperature', ['T', ''], 'K', '300.15 K (27 °C)', '300.15'],
        [
            'shunt_conductance',
            'Shunt conductance',
            ['G', 'S'],
            units.conductance,
            '0 S',
            formatNumber(1e-6 / scale('conductance'))
        ],
        [
            'parallel_capacitance',
            'Parallel capacitance',
            ['C', 'P'],
            units.capacitance,
            `0 ${units.capacitance}`,
            '0.1'
        ]
    ]);

    type BiasKind = 'none' | 'current' | 'voltage';

    const biasKindOf = (bias: DiodeExprInfo['bias']): BiasKind =>
        !bias ? 'none' : 'current' in bias ? 'current' : 'voltage';

    /** The bias as another kind, starting from a typical operating point. */
    function biasAs(kind: BiasKind): DiodeBiasString | undefined {
        if (kind === 'current') return { current: formatNumber(1e-5 / scale('current')) };
        if (kind === 'voltage') return { voltage: formatNumber(-1 / scale('voltage')) };
        return undefined;
    }

    /** The diode with fields changed, `undefined` removing an optional one. */
    function diodeWith(
        target: ElementInfo,
        changes: Partial<Record<DiodeParameter | 'angle' | 'pitch', string | undefined>> & {
            bias?: DiodeBiasString | undefined;
        }
    ): CircuitString {
        const circuit: Record<string, unknown> = {
            ...(toSource(target.circuit) as Record<string, unknown>),
            ...changes
        };
        for (const key of Object.keys(changes)) {
            if (circuit[key] === undefined) delete circuit[key];
        }
        return circuit as CircuitString;
    }

    type Kind = 'parallel' | 'series' | 'diode' | 'touchstone' | 'netlist';

    /** An element waiting for its Touchstone file before it becomes a block. */
    let pending = $state<number | null>(null);

    const shownKind = (target: ElementInfo): Kind =>
        pending === target.id ? 'touchstone' : kindOf(target);

    const kindLabels: Record<Kind, string> = {
        parallel: 'Parallel RLC',
        series: 'Series RLC',
        diode: 'Diode',
        touchstone: 'Touchstone block',
        netlist: 'Circuit'
    };

    const kindOf = (target: ElementInfo): Kind =>
        pending === target.id
            ? 'touchstone'
            : target.circuit.type === 'rlc'
              ? target.circuit.topology
              : target.circuit.type;

    const frequency = $derived({
        scale: frequencyScale[details.units.frequency],
        unit: frequencyUnits[details.units.frequency]
    });

    /** Makes the element a block of the one-port in `file`, keeping the fit's settings. */
    function loadBlock(target: ElementInfo, file: File) {
        return attempt(async () => {
            const port = parseTouchstone(await file.text());
            const previous = target.circuit.type === 'touchstone' ? target.circuit : null;
            await patch(target.id, {
                circuit: {
                    type: 'touchstone',
                    ...port,
                    max_order: previous?.max_order ?? 10,
                    error_limit: previous?.error_limit ?? 0.01,
                    source: file.name
                }
            });
            pending = null;
        });
    }

    /** The block with its fit's settings changed. */
    function blockWith(target: ElementInfo, change: { max_order?: number; error_limit?: number }) {
        const block = target.circuit;
        if (block.type !== 'touchstone') return;
        return attempt(() => patch(target.id, { circuit: { ...block, ...change } }));
    }

    /** The element as a circuit of another kind, keeping what carries over. */
    function asKind(target: ElementInfo, kind: Exclude<Kind, 'touchstone'>): CircuitString {
        if (kind === 'diode') {
            return {
                type: 'diode',
                angle: '0',
                pitch: formatNumber(1),
                saturation_current: '1e-14'
            };
        }
        if (kind === 'netlist') {
            // The RLC circuit as components, so nothing is lost.
            const rlc = target.circuit.type === 'rlc' ? target.circuit : null;
            const values = parts.flatMap((part) => {
                const field = rlc?.[part];
                return field ? [[part, field.expression] as const] : [];
            });
            const type = {
                resistance: 'resistor',
                inductance: 'inductor',
                capacitance: 'capacitor'
            } as const;
            const series = rlc?.topology === 'series';
            const components = (values.length ? values : ([['resistance', '50']] as const)).map(
                ([part, value], k, all) => ({
                    type: type[part],
                    name: `${symbols[part]}1`,
                    nodes: series
                        ? [k === 0 ? '1' : `${k + 1}`, k === all.length - 1 ? '0' : `${k + 2}`]
                        : ['1', '0'],
                    value
                })
            );
            return { type: 'netlist', angle: '0', pitch: formatNumber(1), components };
        }
        if (target.circuit.type === 'rlc') return circuitWith(target, { topology: kind });
        return { type: 'rlc', topology: kind, resistance: '50' };
    }

    async function remove(target: ElementInfo) {
        await attempt(async () => {
            await edits.elements.remove(store, target.id);
            await select(store.id, 'elements', null);
        });
    }

    const symbols: Record<Part, string> = { resistance: 'R', inductance: 'L', capacitance: 'C' };

    function summary(target: ElementInfo): string {
        const place = (point: typeof target.position) => pointText(point, dimension);
        const z = target.end
            ? `${place(target.position)} to ${place(target.end)} ${units.length}`
            : `${place(target.position)} ${units.length}`;
        if (target.circuit.type === 'touchstone') {
            const block = target.circuit;
            return `Touchstone ${block.source ?? block.parameter.toUpperCase()}, ${block.frequencies.length} points · ${z}`;
        }
        if (target.circuit.type === 'netlist') {
            const count = target.circuit.components.length;
            return `Circuit of ${count} ${count === 1 ? 'component' : 'components'} · ${z}`;
        }
        if (target.circuit.type === 'diode') {
            const circuit = target.circuit;
            const bias = circuit.bias
                ? 'current' in circuit.bias
                    ? `, bias ${circuit.bias.current.expression} ${units.current}`
                    : `, bias ${circuit.bias.voltage.expression} ${units.voltage}`
                : '';
            return `Diode at ${circuit.angle.expression}°, pitch ${circuit.pitch.expression} ${units.length}${bias} · ${z}`;
        }
        const circuit = target.circuit;
        const unitOf: Record<Part, string> = {
            resistance: units.resistance,
            inductance: units.inductance,
            capacitance: units.capacitance
        };
        const values = parts.flatMap((part) => {
            const field = circuit[part];
            return field ? [`${symbols[part]} ${field.expression} ${unitOf[part]}`] : [];
        });
        const joint = circuit.topology === 'series' ? ' – ' : ' ∥ ';
        return `${values.join(joint)} · ${z}`;
    }
</script>

{#snippet kindHelp(kind: Kind)}
    {#if kind === 'series'}
        <p>Z = R + jωL + 1/(jωC); a part without a value is a short.</p>
    {:else if kind === 'parallel'}
        <p>Y = 1/R + 1/(jωL) + jωC; a part without a value is open.</p>
    {/if}
    {#if kind === 'series' || kind === 'parallel'}
        <ul>
            <li>At least one part needs a value, and every value must stay positive.</li>
            <li>Values may vary in time with $t, as switches and varactors do.</li>
        </ul>
    {:else if kind === 'touchstone'}
        <p>
            A one-port from a Touchstone file (.s1p, .y1p or .z1p, version 1 or 2.0): its S, Y or Z
            at frequencies, fitted by vector fitting to an admittance Y = G + jωC + Σ r/(jω − p)
            that never gives energy.
        </p>
        <ul>
            <li>
                The lowest order whose RMS error in S is within the limit is used, up to the maximum
                order.
            </li>
            <li>In 1D the block is a sheet with that admittance per square, J = Y E.</li>
            <li>
                A short circuit cannot be fitted, and outside the file's frequencies the fit is an
                extrapolation.
            </li>
        </ul>
    {:else if kind === 'netlist'}
        <!-- prettier-ignore -->
        <p>
            A netlist between pin <code>1</code>
            and ground
            <code>0</code>, as in SPICE: currents flow through a component from its first node to its second.
        </p>
        <p>
            In 1D the element is a square array of the circuit of the given pitch: each sees V₁ − V₀
            = E·pitch along the direction and carries J·pitch.
        </p>
        <p>
            A run starts from the circuit's DC operating point with the pin shorted, as the field is
            at rest, so a bias network holds its bias from the start; the energy balance counts what
            the field adds to it.
        </p>
    {/if}
{/snippet}

<div class="flex h-full min-h-0">
    <EntityList
        title="Elements"
        items={elements}
        selected={element?.id ?? null}
        select={(id) => select(store.id, 'elements', id)}
        {remove}
        {add}
        addLabel="New"
        empty="No lumped elements.">
        {#snippet row(entry)}
            <div class="group">
                <div class="flex items-center gap-2">
                    <span class="truncate">{entry.name}</span>
                    <span class="ml-auto flex shrink-0">
                        <HideToggle projectId={store.id} entry="elements/{entry.id}" />
                    </span>
                </div>
                <div class="text-muted truncate text-xs tabular-nums">{summary(entry)}</div>
            </div>
        {/snippet}
    </EntityList>

    <WorkspaceCanvas />

    {#if canvas()}
        <PaneResizer pane="form" />
    {/if}

    <div class={formPane(canvas())} style:width={formWidth(canvas())}>
        {#if element}
            {@const target = element}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Element name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Kind
                            {#if shownKind(target) !== 'diode'}
                                <Help title={kindLabels[shownKind(target)]}>
                                    {@render kindHelp(shownKind(target))}
                                </Help>
                            {/if}
                        </span>
                        <select
                            class="control"
                            value={kindOf(target)}
                            onchange={(event) => {
                                const kind = event.currentTarget.value as Kind;
                                if (kind === 'touchstone') {
                                    pending = target.id;
                                    return;
                                }
                                pending = null;
                                attempt(() => patch(target.id, { circuit: asKind(target, kind) }));
                            }}>
                            <option value="parallel">Parallel RLC</option>
                            <option value="series">Series RLC</option>
                            <option value="diode">Diode</option>
                            <option value="touchstone">Touchstone block</option>
                            <option value="netlist">Circuit</option>
                        </select>
                    </label>
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                <section class="grid gap-2">
                    <div class="flex items-center gap-1.5">
                        <h3 class="font-semibold">Position</h3>
                        {#if dimension === 'one'}
                            <Help title="Position">
                                <p>Constant, and strictly inside the domain.</p>
                                <p>
                                    In 1D an element is a sheet across the domain at z: RLC values
                                    or a one-port's admittance per square, or an array of diodes or
                                    circuits.
                                </p>
                            </Help>
                        {/if}
                    </div>
                    <Placement
                        {dimension}
                        unit={units.length}
                        position={target.position}
                        end={target.end}
                        commitPosition={(position) => patch(target.id, { position })}
                        commitEnd={(end) => patch(target.id, { end })}
                        parent={target.parent}
                        gap={target.gap}
                        commitPlacing={(placing) => patch(target.id, placing)} />
                </section>
                {#if pending === target.id || target.circuit.type === 'touchstone'}
                    {@const block = target.circuit.type === 'touchstone' ? target.circuit : null}
                    {@const fit = store.model?.elements.find(
                        (entry) => entry.id === target.id
                    )?.block_fit}
                    <section class="grid gap-2">
                        <h3 class="font-semibold">Touchstone block</h3>
                        <div class="flex flex-wrap items-center gap-3">
                            <label class="btn btn-secondary cursor-pointer">
                                {block ? 'Load another file…' : 'Load file…'}
                                <input
                                    type="file"
                                    accept=".s1p,.y1p,.z1p,.ts,.txt"
                                    class="hidden"
                                    onchange={(event) => {
                                        const file = event.currentTarget.files?.[0];
                                        event.currentTarget.value = '';
                                        if (file) loadBlock(target, file);
                                    }} />
                            </label>
                            {#if block}
                                <span class="text-xs">
                                    {block.source ?? 'Data'}: {block.parameter.toUpperCase()},
                                    {block.frequencies.length} points from
                                    {formatNumber(block.frequencies[0] / frequency.scale)} to
                                    {formatNumber(
                                        block.frequencies[block.frequencies.length - 1] /
                                            frequency.scale
                                    )}
                                    {frequency.unit}, {formatNumber(
                                        block.reference_impedance ?? 50
                                    )} Ω
                                </span>
                            {:else}
                                <span class="text-muted text-xs">
                                    The element stays as it is until a file is loaded.
                                </span>
                            {/if}
                        </div>
                        {#if block}
                            <div class="grid grid-cols-2 gap-3">
                                <label class="flex flex-col gap-1">
                                    <span class="label">Maximum order</span>
                                    <input
                                        type="number"
                                        class="control"
                                        min="1"
                                        max="40"
                                        step="1"
                                        value={block.max_order ?? 10}
                                        onchange={(event) =>
                                            blockWith(target, {
                                                max_order: Number(event.currentTarget.value)
                                            })} />
                                </label>
                                <label class="flex flex-col gap-1">
                                    <span class="label">Error limit (RMS of S)</span>
                                    <input
                                        type="number"
                                        class="control"
                                        min="0"
                                        step="any"
                                        value={block.error_limit ?? 0.01}
                                        onchange={(event) =>
                                            blockWith(target, {
                                                error_limit: Number(event.currentTarget.value)
                                            })} />
                                </label>
                            </div>
                            <p class="text-muted text-xs">
                                {#if fit && !store.dirty}
                                    Fitted with order {fit.order}, RMS error in S {fit.error.toExponential(
                                        2
                                    )}: G = {formatNumber(fit.conductance)} S, C = {formatNumber(
                                        fit.capacitance
                                    )} F and {fit.poles.length}
                                    {fit.poles.length === 1 ? 'pole' : 'poles'} (pairs counted once).
                                {:else}
                                    The fit shows once the model is updated.
                                {/if}
                            </p>
                        {/if}
                    </section>
                {:else if target.circuit.type === 'netlist'}
                    <CircuitEditor
                        circuit={target.circuit}
                        {units}
                        diodeParameters={diodeParameters.map(([key, label, , unit, , initial]) => [
                            key,
                            label,
                            unit,
                            initial
                        ])}
                        commit={(circuit) =>
                            attempt(() =>
                                patch(target.id, { circuit: { type: 'netlist', ...circuit } })
                            )} />
                {:else if target.circuit.type === 'diode'}
                    {@const circuit = target.circuit}
                    {@const bias = circuit.bias}
                    <section class="grid gap-2">
                        <div class="flex items-center gap-1.5">
                            <h3 class="font-semibold">Diode</h3>
                            <Help title="Diode">
                                <p>
                                    Forward current flows along the direction, from +x towards +y.
                                </p>
                                <p>
                                    In 1D the sheet is a square array of diodes, one per pitch²:
                                    each sees E·pitch and carries J·pitch.
                                </p>
                                <p>
                                    A run polarized along the direction drives them; across it they
                                    are not there; at another angle the run fails.
                                </p>
                            </Help>
                        </div>
                        <div class="grid grid-cols-2 gap-3">
                            <ExprInput
                                label="Direction"
                                unit="°"
                                info={circuit.angle}
                                commit={(angle) =>
                                    patch(target.id, { circuit: diodeWith(target, { angle }) })} />
                            <ExprInput
                                label="Pitch"
                                unit={units.length}
                                info={circuit.pitch}
                                commit={(pitch) =>
                                    patch(target.id, { circuit: diodeWith(target, { pitch }) })} />
                        </div>
                    </section>
                    <section class="grid gap-2">
                        <div class="flex items-center gap-1.5">
                            <h3 class="font-semibold">Model parameters</h3>
                            <Help title="Model parameters">
                                <p>
                                    The SPICE level-1 junction diode; a parameter without a value
                                    takes SPICE's default.
                                </p>
                                <ul>
                                    <li>
                                        T sets the thermal voltage kT/q, <UnitSymbol
                                            base="G"
                                            sub="S" /> lies across the junction and <UnitSymbol
                                            base="C"
                                            sub="P" /> across the whole diode.
                                    </li>
                                    <li>
                                        With N = 1 and <UnitSymbol base="C" sub="J0" /> = 0 this is CST's
                                        diode: I0 is <UnitSymbol base="I" sub="S" />, R is <UnitSymbol
                                            base="R"
                                            sub="S" />, C is <UnitSymbol base="C" sub="P" />.
                                    </li>
                                    <li>
                                        Parameters may vary in time with $t; M and <UnitSymbol
                                            base="F"
                                            sub="C" /> stay at least 0 and below 1.
                                    </li>
                                </ul>
                            </Help>
                        </div>
                        <div class="grid grid-cols-2 gap-3">
                            {#each diodeParameters as [key, label, symbol, unit, fallback, initial] (key)}
                                <OptionalExpr
                                    {label}
                                    {symbol}
                                    {unit}
                                    info={circuit[key]}
                                    {fallback}
                                    {initial}
                                    commit={(value) =>
                                        patch(target.id, {
                                            circuit: diodeWith(target, { [key]: value })
                                        })} />
                            {/each}
                        </div>
                    </section>
                    <section class="grid gap-2">
                        <div class="flex items-center gap-1.5">
                            <h3 class="font-semibold">Bias</h3>
                            <Help title="Bias">
                                <p>
                                    The DC current through each diode, or the voltage across it with <UnitSymbol
                                        base="R"
                                        sub="S" /> included, both forward positive, as an ideal bias
                                    tee holds them.
                                </p>
                                <p>
                                    Runs solve the waves around that operating point, so
                                    S-parameters are small-signal there.
                                </p>
                                <p>Constant; the diode's parameters must then be constant too.</p>
                            </Help>
                        </div>
                        <div class="grid grid-cols-2 gap-3">
                            <label class="flex flex-col gap-1">
                                <span class="label">Operating point</span>
                                <select
                                    class="control"
                                    value={biasKindOf(bias)}
                                    onchange={(event) =>
                                        attempt(() =>
                                            patch(target.id, {
                                                circuit: diodeWith(target, {
                                                    bias: biasAs(
                                                        event.currentTarget.value as BiasKind
                                                    )
                                                })
                                            })
                                        )}>
                                    <option value="none">At rest</option>
                                    <option value="current">Current</option>
                                    <option value="voltage">Voltage</option>
                                </select>
                            </label>
                            {#if bias && 'current' in bias}
                                <ExprInput
                                    label="Current"
                                    unit={units.current}
                                    info={bias.current}
                                    commit={(current) =>
                                        patch(target.id, {
                                            circuit: diodeWith(target, { bias: { current } })
                                        })} />
                            {:else if bias && 'voltage' in bias}
                                <ExprInput
                                    label="Voltage"
                                    unit={units.voltage}
                                    info={bias.voltage}
                                    commit={(voltage) =>
                                        patch(target.id, {
                                            circuit: diodeWith(target, { bias: { voltage } })
                                        })} />
                            {/if}
                        </div>
                    </section>
                {:else}
                    {@const circuit = target.circuit}
                    <section class="grid gap-2">
                        <h3 class="font-semibold">Circuit</h3>
                        <div class="grid grid-cols-3 gap-3">
                            {#each [['resistance', 'Resistance', units.resistance, formatNumber(50 / scale('resistance'))], ['inductance', 'Inductance', units.inductance, '1'], ['capacitance', 'Capacitance', units.capacitance, '1']] as const as [part, label, unit, initial] (part)}
                                <OptionalExpr
                                    {label}
                                    {unit}
                                    info={circuit[part]}
                                    fallback={circuit.topology === 'series' ? 'Short' : 'Open'}
                                    {initial}
                                    clearLabel="Remove"
                                    commit={(value) =>
                                        patch(target.id, {
                                            circuit: circuitWith(target, { [part]: value })
                                        })} />
                            {/each}
                        </div>
                    </section>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select an element, or create one.</p>
        {/if}
    </div>
</div>
