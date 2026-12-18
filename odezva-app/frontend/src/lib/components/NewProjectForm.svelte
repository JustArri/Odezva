<script lang="ts">
    import { goto } from '$app/navigation';
    import * as api from '$lib/generated/editor/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type {
        Dimension,
        FrequencyUnit,
        LengthUnit,
        TimeUnit
    } from '$lib/generated/editor/models';
    import { frequencyUnits, lengthUnits, timeUnits } from '$lib/units';
    import { savedFolders } from '$lib/state/saved.svelte';

    let name = $state('');
    /** Where its first save goes; empty is the top. */
    let picked = $state('');
    // A folder deleted or renamed meanwhile falls back to the top.
    const folder = $derived(savedFolders().includes(picked) ? picked : '');
    let dimension = $state<Dimension>('one');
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
                    folder,
                    dimension,
                    units: { length, frequency, time },
                    frequencies_of_interest: { start, end }
                })
            );
            await goto(`/projects/${data.id}`);
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = false;
        }
    }

    const field = 'control';
</script>

<form class="border-line bg-panel grid gap-3 rounded-lg border p-4" onsubmit={create}>
    <label class="flex flex-col gap-1">
        <span class="label">Name</span>
        <input class={field} bind:value={name} required placeholder="Dielectric slab" />
    </label>
    <label class="flex flex-col gap-1">
        <span class="label">Folder</span>
        <select
            class={field}
            title="Where the first save puts it"
            value={folder}
            onchange={(event) => (picked = event.currentTarget.value)}>
            <option value="">Top</option>
            {#each savedFolders() as path (path)}
                <option value={path}>{path}</option>
            {/each}
        </select>
    </label>
    <div class="flex flex-col gap-1">
        <span class="label">Dimension</span>
        <div class="flex gap-4">
            <label class="flex items-center gap-2" title="Along z">
                <input type="radio" bind:group={dimension} value="one" />
                <span>1D</span>
            </label>
            <label class="flex items-center gap-2" title="The x–z plane, uniform along y">
                <input type="radio" bind:group={dimension} value="two" />
                <span>2D</span>
            </label>
            <label class="flex items-center gap-2" title="x, y and z">
                <input type="radio" bind:group={dimension} value="three" />
                <span>3D</span>
            </label>
            <span class="text-faint self-center text-xs">
                {dimension === 'one'
                    ? 'along z'
                    : dimension === 'two'
                      ? 'x–z plane, uniform along y'
                      : 'x, y and z'}
            </span>
        </div>
    </div>
    <div class="grid grid-cols-3 gap-3">
        <label class="flex flex-col gap-1">
            <span class="label">Length</span>
            <select class={field} bind:value={length}>
                {#each Object.entries(lengthUnits) as [unit, symbol] (unit)}
                    <option value={unit}>{symbol}</option>
                {/each}
            </select>
        </label>
        <label class="flex flex-col gap-1">
            <span class="label">Frequency</span>
            <select class={field} bind:value={frequency}>
                {#each Object.entries(frequencyUnits) as [unit, symbol] (unit)}
                    <option value={unit}>{symbol}</option>
                {/each}
            </select>
        </label>
        <label class="flex flex-col gap-1">
            <span class="label">Time</span>
            <select class={field} bind:value={time}>
                {#each Object.entries(timeUnits) as [unit, symbol] (unit)}
                    <option value={unit}>{symbol}</option>
                {/each}
            </select>
        </label>
    </div>
    <fieldset class="grid grid-cols-3 gap-x-3 gap-y-1">
        <legend class="label col-span-3 mb-1">
            Frequencies of interest ({frequencyUnits[frequency]})
        </legend>
        <label class="flex flex-col gap-1">
            <span class="label">From</span>
            <input class="{field} font-mono" bind:value={start} required />
        </label>
        <label class="flex flex-col gap-1">
            <span class="label">To</span>
            <input class="{field} font-mono" bind:value={end} required />
        </label>
    </fieldset>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
    <div class="flex items-center justify-between">
        <span class="text-faint text-xs">The dimension is fixed for a project's lifetime.</span>
        <button type="submit" class="btn btn-primary" disabled={busy || !name.trim()}>
            Create project
        </button>
    </div>
</form>
