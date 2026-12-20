<script lang="ts">
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import type {
        ComponentExprInfo,
        ComponentString,
        NetlistExprInfo,
        NetlistString
    } from '$lib/generated/editor/models';
    import { toSource } from '$lib/source';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    type Units = {
        length: string;
        resistance: string;
        inductance: string;
        capacitance: string;
        voltage: string;
        current: string;
        conductance: string;
    };

    let {
        circuit,
        units,
        diodeParameters,
        commit
    }: {
        circuit: NetlistExprInfo;
        units: Units;
        /** Each diode parameter's name, label, unit and a value to start from. */
        diodeParameters: [string, string, string, string][];
        commit: (circuit: NetlistString) => Promise<unknown>;
    } = $props();

    type Type = ComponentString['type'];

    /** Each type's label, letter as in SPICE and value's label and unit. */
    const types = $derived<Record<Type, [string, string, string, string]>>({
        resistor: ['Resistor', 'R', 'Resistance', units.resistance],
        inductor: ['Inductor', 'L', 'Inductance', units.inductance],
        capacitor: ['Capacitor', 'C', 'Capacitance', units.capacitance],
        coupling: ['Coupling', 'K', 'Coefficient k', ''],
        voltage_source: ['Voltage source', 'V', 'Voltage', units.voltage],
        current_source: ['Current source', 'I', 'Current', units.current],
        vcvs: ['Voltage-controlled voltage source', 'E', 'Gain', ''],
        vccs: ['Voltage-controlled current source', 'G', 'Transconductance', units.conductance],
        cccs: ['Current-controlled current source', 'F', 'Gain', ''],
        ccvs: ['Current-controlled voltage source', 'H', 'Transresistance', units.resistance],
        diode: ['Diode', 'D', '', '']
    });

    const source = $derived(toSource(circuit) as NetlistString);

    /** The circuit with component `index` replaced, or removed if `null`. */
    function withComponent(index: number, component: ComponentString | null): NetlistString {
        const components = source.components.slice();
        if (component) components[index] = component;
        else components.splice(index, 1);
        return { ...source, components };
    }

    /** A name for a new component of `type`, unused in the circuit. */
    function freshName(type: Type): string {
        const letter = types[type][1];
        const names = new Set(source.components.map((component) => component.name));
        let n = 1;
        while (names.has(`${letter}${n}`)) n += 1;
        return `${letter}${n}`;
    }

    /** A component of `type` taking over what carries over from `from`. */
    function asType(from: ComponentString, type: Type): ComponentString {
        const name = from.type === type ? from.name : freshName(type);
        const nodes = 'nodes' in from ? from.nodes : ['1', '0'];
        const value = 'value' in from ? from.value : '1';
        const inductors = source.components
            .filter((component) => component.type === 'inductor')
            .map((component) => component.name);
        const voltage = source.components.find((c) => c.type === 'voltage_source')?.name ?? 'V1';
        switch (type) {
            case 'coupling':
                return {
                    type,
                    name,
                    inductors: [inductors[0] ?? 'L1', inductors[1] ?? 'L2'],
                    value: '0.5'
                };
            case 'vcvs':
            case 'vccs':
                return { type, name, nodes, controls: ['1', '0'], value };
            case 'cccs':
            case 'ccvs':
                return { type, name, nodes, control: voltage, value };
            case 'diode':
                return { type, name, nodes, parameters: { saturation_current: '1e-14' } };
            default:
                return { type, name, nodes, value };
        }
    }

    const fresh = (): ComponentString => ({
        type: 'resistor',
        name: freshName('resistor'),
        nodes: ['1', '0'],
        value: '50'
    });

    /** The component's source with `key` set. */
    function set(index: number, key: string, value: unknown): NetlistString {
        return withComponent(index, {
            ...source.components[index],
            [key]: value
        } as ComponentString);
    }

    /** A pair of names with one changed. */
    const pair = (names: string[], at: number, name: string) =>
        names.map((old, k) => (k === at ? name.trim() : old));

    const labelOf = (key: string) =>
        diodeParameters.find(([name]) => name === key) ?? [key, key, '', '1'];

    function summary(component: ComponentExprInfo): string {
        const ends =
            component.type === 'coupling'
                ? component.inductors.join(' ↔ ')
                : component.nodes.join(' → ');
        if (component.type === 'diode') return ends;
        const unit = types[component.type][3];
        return `${ends}, ${component.value.expression}${unit ? ` ${unit}` : ''}`;
    }
</script>

<section class="grid gap-3">
    <h3 class="font-semibold">Circuit</h3>
    <p class="text-muted text-xs">
        A netlist between pin <code>1</code>
        and ground
        <code>0</code>
        , as in SPICE: currents flow through a component from its first node to its second. In 1D the
        element is a square array of the circuit of the given pitch: each sees V₁ − V₀ = E·pitch along
        the direction and carries J·pitch. A run starts from the circuit's DC operating point with the
        pin shorted, as the field is at rest, so a bias network holds its bias from the start; the energy
        balance counts what the field adds to it.
    </p>
    <div class="grid grid-cols-2 gap-3">
        <ExprInput
            label="Direction"
            unit="°"
            info={circuit.angle}
            commit={(angle) => commit({ ...source, angle })} />
        <ExprInput
            label="Pitch"
            unit={units.length}
            info={circuit.pitch}
            commit={(pitch) => commit({ ...source, pitch })} />
    </div>

    <div class="grid gap-2">
        {#each circuit.components as component, index (index)}
            {@const own = source.components[index]}
            <div class="border-line grid gap-2 rounded-md border p-3">
                <div class="flex flex-wrap items-end gap-2">
                    <label class="flex flex-col gap-1">
                        <span class="label">Type</span>
                        <select
                            class="control w-44"
                            value={component.type}
                            onchange={(event) =>
                                commit(
                                    withComponent(
                                        index,
                                        asType(own, event.currentTarget.value as Type)
                                    )
                                )}>
                            {#each Object.entries(types) as [type, [label, letter]] (type)}
                                <option value={type}>{letter} · {label}</option>
                            {/each}
                        </select>
                    </label>
                    <div class="flex w-24 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            mono
                            label="Component name"
                            value={component.name}
                            commit={(name) => commit(set(index, 'name', name.trim()))} />
                    </div>
                    {#if component.type === 'coupling'}
                        {#each component.inductors as inductor, end (end)}
                            <div class="flex w-24 flex-col gap-1">
                                <span class="label">Inductor {end + 1}</span>
                                <TextCell
                                    boxed
                                    mono
                                    label="Inductor {end + 1}"
                                    value={inductor}
                                    commit={(name) =>
                                        commit(
                                            set(
                                                index,
                                                'inductors',
                                                pair(component.inductors, end, name)
                                            )
                                        )} />
                            </div>
                        {/each}
                    {:else}
                        {#each component.nodes as node, end (end)}
                            <div class="flex w-20 flex-col gap-1">
                                <span class="label">
                                    {component.type === 'diode'
                                        ? end === 0
                                            ? 'Anode'
                                            : 'Cathode'
                                        : end === 0
                                          ? 'Node +'
                                          : 'Node −'}
                                </span>
                                <TextCell
                                    boxed
                                    mono
                                    label="Node {end + 1}"
                                    value={node}
                                    commit={(name) =>
                                        commit(
                                            set(index, 'nodes', pair(component.nodes, end, name))
                                        )} />
                            </div>
                        {/each}
                    {/if}
                    {#if component.type === 'vcvs' || component.type === 'vccs'}
                        {#each component.controls as node, end (end)}
                            <div class="flex w-20 flex-col gap-1">
                                <span class="label">Control {end === 0 ? '+' : '−'}</span>
                                <TextCell
                                    boxed
                                    mono
                                    label="Control node {end + 1}"
                                    value={node}
                                    commit={(name) =>
                                        commit(
                                            set(
                                                index,
                                                'controls',
                                                pair(component.controls, end, name)
                                            )
                                        )} />
                            </div>
                        {/each}
                    {:else if component.type === 'cccs' || component.type === 'ccvs'}
                        <div class="flex w-24 flex-col gap-1">
                            <span class="label">Through</span>
                            <TextCell
                                boxed
                                mono
                                label="Controlling voltage source"
                                value={component.control}
                                commit={(name) => commit(set(index, 'control', name.trim()))} />
                        </div>
                    {/if}
                    <button
                        type="button"
                        aria-label="Remove component"
                        title="Remove component"
                        class="text-danger hover:bg-danger-soft ml-auto rounded p-1.5 disabled:opacity-40 disabled:hover:bg-transparent"
                        onclick={() => commit(withComponent(index, null))}>
                        <Icon icon={trash} class="size-4" />
                    </button>
                </div>
                {#if component.type !== 'diode'}
                    <ExprInput
                        label={types[component.type][2]}
                        unit={types[component.type][3]}
                        info={component.value}
                        commit={(value) => commit(set(index, 'value', value))} />
                {:else}
                    {@const parameters = component.parameters ?? {}}
                    {@const ownParameters = own.type === 'diode' ? (own.parameters ?? {}) : {}}
                    <div class="grid grid-cols-2 gap-2">
                        {#each Object.entries(parameters) as [key, info] (key)}
                            {@const [, label, unit] = labelOf(key)}
                            <div class="flex items-end gap-1">
                                <div class="flex-1">
                                    <ExprInput
                                        {label}
                                        {unit}
                                        {info}
                                        commit={(value) =>
                                            commit(
                                                set(index, 'parameters', {
                                                    ...ownParameters,
                                                    [key]: value
                                                })
                                            )} />
                                </div>
                                <button
                                    type="button"
                                    class="btn btn-ghost"
                                    title="Back to SPICE's default"
                                    onclick={() => {
                                        const rest = { ...ownParameters };
                                        delete rest[key];
                                        commit(set(index, 'parameters', rest));
                                    }}>
                                    ×
                                </button>
                            </div>
                        {/each}
                    </div>
                    <label class="flex items-center gap-2 text-xs">
                        <span class="text-muted">Add parameter</span>
                        <select
                            class="control"
                            value=""
                            onchange={(event) => {
                                const key = event.currentTarget.value;
                                event.currentTarget.value = '';
                                if (key)
                                    commit(
                                        set(index, 'parameters', {
                                            ...ownParameters,
                                            [key]: labelOf(key)[3]
                                        })
                                    );
                            }}>
                            <option value="">Choose…</option>
                            {#each diodeParameters.filter(([key]) => !(key in parameters)) as [key, label] (key)}
                                <option value={key}>{label}</option>
                            {/each}
                        </select>
                        <span class="text-muted">The rest take SPICE's defaults.</span>
                    </label>
                {/if}
                <div class="text-faint text-xs">{summary(component)}</div>
            </div>
        {/each}
    </div>
    <div>
        <button
            type="button"
            class="btn btn-secondary"
            onclick={() => commit({ ...source, components: [...source.components, fresh()] })}>
            Add component
        </button>
    </div>
</section>
