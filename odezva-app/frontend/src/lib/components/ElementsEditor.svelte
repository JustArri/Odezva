<script lang="ts">
    import Icon from '@iconify/svelte';
    import zap from '@iconify-icons/lucide/zap';
    import plus from '@iconify-icons/lucide/plus';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        CircuitString,
        DiodeBiasString,
        DiodeExprInfo,
        DiodeString,
        ElementInfo,
        ElementPatch,
        ElementPortString,
        Topology
    } from '$lib/generated/editor/models';
    import { besidePoint, middlePoint, originPoint, pathEnd, pointSource } from '$lib/points';
    import { heldForElement, holdForElement, takeBlock } from '$lib/blockHandoff.svelte';
    import { freshName } from '$lib/materials';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select } from '$lib/selection';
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
    import TouchstoneFields from './TouchstoneFields.svelte';
    import ExprInput from './ExprInput.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import Placement from './Placement.svelte';
    import UnitSymbol from './UnitSymbol.svelte';
    import TextCell from './TextCell.svelte';
    import Help from './Help.svelte';

    /**
     * A part of the elements' editing, shown in the geometry page: the form of
     * element `id`, or the control that adds one.
     */
    let {
        store,
        part,
        id = null,
        inside = null
    }: {
        store: ProjectStore;
        part: 'form' | 'add';
        id?: number | null;
        /** The node a new one goes in, if any. */
        inside?: number | null;
    } = $props();

    const details = $derived(store.details!);
    const dimension = $derived(details.domain.dimension);
    const elements = $derived(details.elements);
    const element = $derived(elements.find((entry) => entry.id === id) ?? null);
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

    /** Where a new one starts: in the node it goes in, at its origin; else the objects' middle. */
    const start = () => (inside != null ? originPoint(details) : middlePoint(details));

    function add() {
        return attempt(async () => {
            const id = await edits.elements.create(store, {
                name: freshName('element', elements),
                position: start(),
                end: pathEnd(details, start()),
                circuit: { type: 'rlc', topology: 'parallel', resistance: '50' },
                parent: inside
            });
            await select(store.id, 'elements', id);
        });
    }

    const patch = (id: number, fields: ElementPatch) => edits.elements.update(store, id, fields);

    // A result handed in as a block becomes a new element here, its file
    // waiting in the element's form for its ports to be chosen.
    $effect(() => {
        if (part !== 'add') return;
        const file = takeBlock(store.id);
        if (!file) return;
        attempt(async () => {
            const id = await edits.elements.create(store, {
                name: freshName('block', elements),
                position: start(),
                end: pathEnd(details, start()),
                circuit: { type: 'rlc', topology: 'parallel', resistance: '50' },
                parent: inside
            });
            holdForElement(id, file);
            await select(store.id, 'elements', id);
        });
    });

    /** Its ports past the first, as sources. */
    const portSources = (target: ElementInfo): ElementPortString[] =>
        (target.ports ?? []).map((port) => ({
            position: pointSource(port.position, dimension),
            end: pointSource(port.end, dimension)
        }));

    /**
     * Makes `target` the block `circuit`, with a path for each of its ports:
     * those it has kept, new ones beside the first.
     */
    function setBlock(target: ElementInfo, circuit: CircuitString) {
        const count = circuit.type === 'touchstone' ? (circuit.ports ?? 1) - 1 : 0;
        const kept = portSources(target).slice(0, count);
        const position = pointSource(target.position, dimension);
        const end = target.end ? pointSource(target.end, dimension) : pathEnd(details, position);
        const ports = Array.from(
            { length: count },
            (_, k) =>
                kept[k] ?? {
                    position: besidePoint(details, position, k + 1),
                    end: besidePoint(details, end ?? position, k + 1)
                }
        );
        return patch(target.id, { circuit, ports });
    }

    /** Port `k` past the first with `change` made. */
    function patchPort(target: ElementInfo, k: number, change: Partial<ElementPortString>) {
        const ports = portSources(target);
        ports[k] = { ...ports[k], ...change };
        return patch(target.id, { ports });
    }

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
        pending === target.id || heldForElement(target.id) ? 'touchstone' : kindOf(target);

    const kindLabels: Record<Kind, string> = {
        parallel: 'Parallel RLC',
        series: 'Series RLC',
        diode: 'Diode',
        touchstone: 'Touchstone block',
        netlist: 'Circuit'
    };

    const kindOf = (target: ElementInfo): Kind =>
        pending === target.id || heldForElement(target.id)
            ? 'touchstone'
            : target.circuit.type === 'rlc'
              ? target.circuit.topology
              : target.circuit.type;

    const frequency = $derived({
        scale: frequencyScale[details.units.frequency],
        unit: frequencyUnits[details.units.frequency]
    });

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
            A block from a Touchstone file (.sNp, .yNp, .zNp or .ts, version 1 or 2.0): its S, Y or
            Z at frequencies, fitted by vector fitting to an admittance Y = G + jωC + Σ R/(jω − p)
            that never gives energy.
        </p>
        <p>
            In 3D a file of 2 to 8 ports makes a multiport block, a path per port; a file of more
            ports than wanted keeps some, the rest taken as matched. A job's S-parameters come in
            the same way, by Use as a block in its results.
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

{#snippet form()}
    {#if element}
        {@const target = element}
        {@const names =
            target.circuit.type === 'touchstone' ? (target.circuit.port_names ?? []) : []}
        {@const multiport = (target.ports?.length ?? 0) > 0}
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
                            // Only a multiport block has ports past the first.
                            const ports = target.ports?.length ? { ports: [] } : {};
                            attempt(() =>
                                patch(target.id, { circuit: asKind(target, kind), ...ports })
                            );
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
                    <h3 class="font-semibold">
                        {multiport ? `Port 1${names[0] ? ` · ${names[0]}` : ''}` : 'Position'}
                    </h3>
                    {#if dimension === 'one'}
                        <Help title="Position">
                            <p>Constant, and strictly inside the domain.</p>
                            <p>
                                In 1D an element is a sheet across the domain at z: RLC values or a
                                one-port's admittance per square, or an array of diodes or circuits.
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
            {#each target.ports ?? [] as port, k (k)}
                <section class="grid gap-2">
                    <h3 class="font-semibold">
                        Port {k + 2}{names[k + 1] ? ` · ${names[k + 1]}` : ''}
                    </h3>
                    <Placement
                        {dimension}
                        unit={units.length}
                        position={port.position}
                        end={port.end}
                        commitPosition={(position) => patchPort(target, k, { position })}
                        commitEnd={async (end) => {
                            if (end) await patchPort(target, k, { end });
                        }} />
                </section>
            {/each}
            {#if pending === target.id || heldForElement(target.id) || target.circuit.type === 'touchstone'}
                {@const block = target.circuit.type === 'touchstone' ? target.circuit : null}
                {@const fit = store.model?.elements.find(
                    (entry) => entry.id === target.id
                )?.block_fit}
                <TouchstoneFields
                    projectId={store.id}
                    {dimension}
                    {block}
                    {frequency}
                    fit={store.dirty ? null : fit}
                    fitNote="The fit shows once the model is updated."
                    waiting="The element stays as it is until a file is loaded."
                    held={heldForElement(target.id)}
                    commit={(circuit) =>
                        attempt(async () => {
                            await setBlock(target, circuit);
                            holdForElement(target.id, null);
                            pending = null;
                        })} />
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
                            <p>Forward current flows along the direction, from +x towards +y.</p>
                            <p>
                                In 1D the sheet is a square array of diodes, one per pitch²: each
                                sees E·pitch and carries J·pitch.
                            </p>
                            <p>
                                A run polarized along the direction drives them; across it they are
                                not there; at another angle the run fails.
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
                                The SPICE level-1 junction diode; a parameter without a value takes
                                SPICE's default.
                            </p>
                            <ul>
                                <li>
                                    T sets the thermal voltage kT/q, <UnitSymbol base="G" sub="S" />
                                    lies across the junction and <UnitSymbol base="C" sub="P" /> across
                                    the whole diode.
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
                                    sub="S" /> included, both forward positive, as an ideal bias tee
                                holds them.
                            </p>
                            <p>
                                Runs solve the waves around that operating point, so S-parameters
                                are small-signal there.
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
                                                bias: biasAs(event.currentTarget.value as BiasKind)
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
{/snippet}

{#if part === 'form'}
    {@render form()}
{:else}
    <button
        type="button"
        class="btn btn-ghost btn-sm text-accent size-7 px-0"
        title={inside != null
            ? 'Add a lumped element in the selected node'
            : 'Add a lumped element'}
        aria-label="Add an element"
        onclick={add}>
        <span class="relative">
            <Icon icon={zap} class="size-3.5" />
            <Icon
                icon={plus}
                class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
        </span>
    </button>
{/if}
