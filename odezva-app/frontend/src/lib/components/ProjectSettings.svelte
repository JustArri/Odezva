<script lang="ts">
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { Units } from '$lib/generated/editor/models';
    import {
        capacitanceUnits,
        frequencyUnits,
        inductanceUnits,
        lengthUnits,
        timeUnits
    } from '$lib/units';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import ExprInput from './ExprInput.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const range = $derived(details.frequencies_of_interest);
    const unit = $derived(frequencyUnits[details.units.frequency]);
    let error = $state<string | null>(null);

    async function setUnit<K extends keyof Units>(key: K, value: Units[K]) {
        error = null;
        try {
            await edits.setUnits(store, { ...details.units, [key]: value });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const select = 'control';
</script>

<div class="grid max-w-2xl gap-8 p-6">
    <section>
        <h2 class="text-base font-semibold">Units</h2>
        <p class="text-muted mt-1">
            Expressions are written in these units. Changing a unit keeps the expressions, so their
            meaning changes.
        </p>
        <div class="mt-3 grid grid-cols-3 gap-3">
            {#each [['length', 'Length', lengthUnits], ['frequency', 'Frequency', frequencyUnits], ['time', 'Time', timeUnits], ['inductance', 'Inductance', inductanceUnits], ['capacitance', 'Capacitance', capacitanceUnits]] as const as [key, label, options] (key)}
                <label class="flex flex-col gap-1">
                    <span class="label">{label}</span>
                    <select
                        class={select}
                        value={details.units[key]}
                        onchange={(event) =>
                            setUnit(key, event.currentTarget.value as Units[typeof key])}>
                        {#each Object.entries(options) as [value, symbol] (value)}
                            <option {value}>{symbol}</option>
                        {/each}
                    </select>
                </label>
            {/each}
        </div>
        {#if error}
            <p class="text-danger mt-2 text-xs">{error}</p>
        {/if}
    </section>

    <section>
        <h2 class="text-base font-semibold">Frequencies of interest</h2>
        <p class="text-muted mt-1">
            Where you want answers: S-parameters and spectra span it, and the mesh is fine enough
            for it. The built-in Gaussian covers it; signals that do not are warned about. Both ends
            must be constant.
        </p>
        <div class="mt-3 grid grid-cols-2 gap-3">
            <ExprInput
                label="From"
                {unit}
                info={range.start}
                commit={(start) =>
                    edits.setFrequenciesOfInterest(store, { start, end: range.end.expression })} />
            <ExprInput
                label="To"
                {unit}
                info={range.end}
                commit={(end) =>
                    edits.setFrequenciesOfInterest(store, {
                        start: range.start.expression,
                        end
                    })} />
        </div>
    </section>
</div>
