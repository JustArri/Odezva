<script lang="ts">
    import { goto } from '$app/navigation';
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { FrequencyUnit, LengthUnit, TimeUnit } from '$lib/generated/models';
    import { frequencyUnits, lengthUnits, timeUnits } from '$lib/units';

    let name = $state('');
    let length = $state<LengthUnit>('mm');
    let frequency = $state<FrequencyUnit>('GHz');
    let time = $state<TimeUnit>('ns');
    let start = $state('1');
    let end = $state('10');
    let busy = $state(false);
    let error = $state<string | null>(null);

    async function create(event: SubmitEvent) {
        event.preventDefault();
        busy = true;
        error = null;
        try {
            const { data } = ok(
                await api.createProject({
                    name: name.trim(),
                    units: { length, frequency, time },
                    frequency_range: { start, end }
                })
            );
            await goto(`/projects/${data.id}`);
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = false;
        }
    }

    const field = 'rounded border border-line bg-raised px-2 py-1 outline-none focus:border-accent';
</script>

<form class="border-line bg-panel grid gap-3 rounded border p-4" onsubmit={create}>
    <label class="flex flex-col gap-1">
        <span class="text-muted text-xs">Name</span>
        <input class={field} bind:value={name} required placeholder="Dielectric slab" />
    </label>
    <div class="grid grid-cols-3 gap-3">
        <label class="flex flex-col gap-1">
            <span class="text-muted text-xs">Length</span>
            <select class={field} bind:value={length}>
                {#each Object.entries(lengthUnits) as [unit, symbol] (unit)}
                    <option value={unit}>{symbol}</option>
                {/each}
            </select>
        </label>
        <label class="flex flex-col gap-1">
            <span class="text-muted text-xs">Frequency</span>
            <select class={field} bind:value={frequency}>
                {#each Object.entries(frequencyUnits) as [unit, symbol] (unit)}
                    <option value={unit}>{symbol}</option>
                {/each}
            </select>
        </label>
        <label class="flex flex-col gap-1">
            <span class="text-muted text-xs">Time</span>
            <select class={field} bind:value={time}>
                {#each Object.entries(timeUnits) as [unit, symbol] (unit)}
                    <option value={unit}>{symbol}</option>
                {/each}
            </select>
        </label>
    </div>
    <div class="grid grid-cols-2 gap-3">
        <label class="flex flex-col gap-1">
            <span class="text-muted text-xs">Frequency from ({frequencyUnits[frequency]})</span>
            <input class="{field} font-mono" bind:value={start} required />
        </label>
        <label class="flex flex-col gap-1">
            <span class="text-muted text-xs">to ({frequencyUnits[frequency]})</span>
            <input class="{field} font-mono" bind:value={end} required />
        </label>
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
    <div class="flex items-center justify-between">
        <span class="text-faint text-xs">1D; the dimension is fixed for a project's lifetime.</span>
        <button
            type="submit"
            class="bg-accent text-on-accent rounded px-3 py-1.5 font-medium hover:opacity-90 disabled:opacity-50"
            disabled={busy || !name.trim()}>
            Create project
        </button>
    </div>
</form>
