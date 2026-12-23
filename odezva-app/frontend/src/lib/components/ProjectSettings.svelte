<script lang="ts">
    import Help from './Help.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type { Units } from '$lib/generated/editor/models';
    import { fullUnits, unitKinds, unitOf } from '$lib/units';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import ExprInput from './ExprInput.svelte';
    import { solvers } from '$lib/state/solvers.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const range = $derived(details.frequencies_of_interest);
    const unit = $derived(unitOf(details.units, 'frequency').symbol);
    let error = $state<string | null>(null);
    let keepValues = $state(true);
    let unscaled = $state<string[]>([]);

    /** Each solver's number settings with their quantities, for the rescale. */
    function settingQuantities() {
        return Object.fromEntries(
            solvers().map((solver) => [
                solver.id,
                Object.fromEntries(
                    solver.settings.flatMap((spec) =>
                        spec.kind.type === 'number' ? [[spec.key, spec.kind.quantity]] : []
                    )
                )
            ])
        );
    }

    async function setUnit<K extends keyof Units>(key: K, value: Units[K]) {
        error = null;
        unscaled = [];
        const units = { ...details.units, [key]: value };
        try {
            if (keepValues) unscaled = await edits.rescaleUnits(store, units, settingQuantities());
            else await edits.setUnits(store, units);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const select = 'control';
</script>

<div class="grid max-w-2xl gap-8 p-6">
    <section>
        <div class="flex items-center gap-1.5">
            <h2 class="text-base font-semibold">Units</h2>
            <Help title="Units">
                <p>Expressions are written in these units.</p>
                <p>
                    Changing a unit rewrites every field to keep its value: numbers are converted,
                    and an expression gets a factor around it. Without that, the expressions stay as
                    written and their meaning changes.
                </p>
            </Help>
        </div>
        <label class="mt-3 flex items-center gap-2">
            <input type="checkbox" bind:checked={keepValues} />
            <span>Keep values when a unit changes</span>
        </label>
        <div class="mt-3 grid grid-cols-3 gap-3">
            {#each unitKinds as { key, label, symbols: options } (key)}
                <label class="flex flex-col gap-1">
                    <span class="label">{label}</span>
                    <select
                        class={select}
                        value={fullUnits(details.units)[key]}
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
        {#if unscaled.length}
            <p class="text-warn mt-2 text-xs">
                Kept as written, since no solver gave their quantity: {unscaled.join(', ')}.
            </p>
        {/if}
    </section>

    <section>
        <div class="flex items-center gap-1.5">
            <h2 class="text-base font-semibold">Frequencies of interest</h2>
            <Help title="Frequencies of interest">
                <p>Where you want answers:</p>
                <ul>
                    <li>S-parameters and spectra span it;</li>
                    <li>the mesh is fine enough for it;</li>
                    <li>the built-in Gaussian covers it; signals that do not are warned about.</li>
                </ul>
                <p>Both ends must be constant.</p>
            </Help>
        </div>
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
