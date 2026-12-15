<script lang="ts">
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        CircuitString,
        ElementInfo,
        ElementPatch,
        Topology
    } from '$lib/generated/editor/models';
    import { domainExtent } from '$lib/geometry';
    import { freshName } from '$lib/materials';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { toSource } from '$lib/source';
    import { capacitanceUnits, formatNumber, inductanceUnits, lengthUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const elements = $derived(details.elements);
    const element = $derived(elements.find((entry) => entry.id === selectedId()) ?? null);
    const units = $derived({
        length: lengthUnits[details.units.length],
        inductance: inductanceUnits[details.units.inductance ?? 'nH'],
        capacitance: capacitanceUnits[details.units.capacitance ?? 'pF']
    });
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
            const extent = domainExtent(details);
            const z = extent ? formatNumber((extent.box.start + extent.box.end) / 2) : '0';
            const id = await edits.elements.create(store, {
                name: freshName('element', elements),
                position: { z },
                circuit: { type: 'rlc', topology: 'parallel', resistance: '50' }
            });
            await select(store.id, 'elements', id);
        });
    }

    const patch = (id: number, fields: ElementPatch) => edits.elements.update(store, id, fields);

    /** The circuit with one part changed, `undefined` removing it. */
    function circuitWith(
        target: ElementInfo,
        changes: Partial<Record<Part, string | undefined>> & { topology?: Topology }
    ): CircuitString {
        const circuit = { ...(toSource(target.circuit) as CircuitString), ...changes };
        for (const part of parts) if (circuit[part] === undefined) delete circuit[part];
        return circuit;
    }

    async function remove(target: ElementInfo) {
        const answer = await ask(`Delete element ‘${target.name}’?`, 'Undo brings it back.', [
            { label: 'Delete', value: 'delete', tone: 'danger' }
        ]);
        if (answer !== 'delete') return;
        await attempt(async () => {
            await edits.elements.remove(store, target.id);
            await select(store.id, 'elements', null);
        });
    }

    const symbols: Record<Part, string> = { resistance: 'R', inductance: 'L', capacitance: 'C' };

    function summary(target: ElementInfo): string {
        const unitOf: Record<Part, string> = {
            resistance: 'Ω',
            inductance: units.inductance,
            capacitance: units.capacitance
        };
        const values = parts.flatMap((part) => {
            const field = target.circuit[part];
            return field ? [`${symbols[part]} ${field.expression} ${unitOf[part]}`] : [];
        });
        const joint = target.circuit.topology === 'series' ? ' – ' : ' ∥ ';
        return `${values.join(joint)} · z = ${target.position.z?.expression ?? '?'} ${units.length}`;
    }
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Elements"
        items={elements}
        selected={element?.id ?? null}
        select={(id) => select(store.id, 'elements', id)}
        {add}
        addLabel="New"
        empty="No lumped elements.">
        {#snippet row(entry)}
            <div class="truncate">{entry.name}</div>
            <div class="text-muted truncate text-xs tabular-nums">{summary(entry)}</div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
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
                        <span class="label">Topology</span>
                        <select
                            class="control"
                            value={target.circuit.topology}
                            onchange={(event) =>
                                attempt(() =>
                                    patch(target.id, {
                                        circuit: circuitWith(target, {
                                            topology: event.currentTarget.value as Topology
                                        })
                                    })
                                )}>
                            <option value="parallel">Parallel RLC</option>
                            <option value="series">Series RLC</option>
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
                    <h3 class="font-semibold">Position</h3>
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="z"
                            unit={units.length}
                            info={target.position.z!}
                            commit={(z) => patch(target.id, { position: { z } })} />
                    </div>
                    <p class="text-muted text-xs">
                        Constant, and strictly inside the domain. In 1D an element is a sheet across
                        the domain at z, its values per square.
                    </p>
                </section>
                <section class="grid gap-2">
                    <h3 class="font-semibold">Circuit</h3>
                    <div class="grid grid-cols-3 gap-3">
                        {#each [['resistance', 'Resistance', 'Ω', '50'], ['inductance', 'Inductance', units.inductance, '1'], ['capacitance', 'Capacitance', units.capacitance, '1']] as const as [part, label, unit, initial] (part)}
                            <OptionalExpr
                                {label}
                                {unit}
                                info={target.circuit[part]}
                                fallback={target.circuit.topology === 'series' ? 'Short' : 'Open'}
                                {initial}
                                clearLabel="Remove"
                                commit={(value) =>
                                    patch(target.id, {
                                        circuit: circuitWith(target, { [part]: value })
                                    })} />
                        {/each}
                    </div>
                    <p class="text-muted text-xs">
                        {target.circuit.topology === 'series'
                            ? 'Z = R + jωL + 1/(jωC); a part without a value is a short.'
                            : 'Y = 1/R + 1/(jωL) + jωC; a part without a value is open.'}
                        At least one part needs a value, and every value must stay positive. Values may
                        vary in time with $t, as switches and varactors do.
                    </p>
                </section>
            </div>
        {:else}
            <p class="text-muted p-5">Select an element, or create one.</p>
        {/if}
    </div>
</div>
