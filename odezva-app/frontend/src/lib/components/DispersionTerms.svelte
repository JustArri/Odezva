<script lang="ts">
    import Icon from '@iconify/svelte';
    import trash from '@iconify-icons/lucide/trash-2';
    import type {
        DispersionTermExprInfo,
        DispersionTermString,
        Units
    } from '$lib/generated/models';
    import { frequencyUnits, timeUnits } from '$lib/units';
    import { newTerm, termFields, termNames, termSource, type TermType } from '$lib/materials';
    import { errorMessage } from '$lib/api/fetch';
    import ExprInput from './ExprInput.svelte';

    let {
        title,
        terms,
        units,
        commit
    }: {
        title: string;
        terms: DispersionTermExprInfo[];
        units: Units;
        /** Sends the whole new list of terms. */
        commit: (terms: DispersionTermString[]) => Promise<unknown>;
    } = $props();

    const sources = $derived(terms.map(termSource));
    let error = $state<string | null>(null);

    async function send(next: DispersionTermString[]) {
        error = null;
        try {
            await commit(next);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function setField(index: number, key: string, expression: string) {
        const next = sources.map((term) => ({ ...term }));
        (next[index] as Record<string, string>)[key] = expression;
        return commit(next);
    }

    const unitOf = (unit: 'time' | 'frequency' | null) =>
        unit === 'time'
            ? timeUnits[units.time]
            : unit === 'frequency'
              ? frequencyUnits[units.frequency]
              : '';

    const field = (term: DispersionTermExprInfo, key: string) =>
        (term as unknown as Record<string, { expression: string; value: never }>)[key];
</script>

<section class="grid gap-2">
    <div class="flex items-center gap-2">
        <h3 class="text-muted text-xs font-medium tracking-wide uppercase">{title}</h3>
        <div class="ml-auto flex gap-1">
            {#each Object.keys(termNames) as TermType[] as type (type)}
                <button
                    type="button"
                    class="border-line hover:bg-hover rounded border px-2 py-0.5 text-xs"
                    onclick={() => send([...sources, newTerm(type)])}>
                    + {termNames[type]}
                </button>
            {/each}
        </div>
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
    {#each terms as term, index (index)}
        <div
            class="border-line grid grid-cols-[5rem_1fr_auto] items-start gap-3 rounded border p-2">
            <span class="pt-6 text-xs font-medium">{termNames[term.type]}</span>
            <div class="grid grid-cols-3 gap-2">
                {#each termFields[term.type] as spec (spec.key)}
                    <ExprInput
                        label={spec.label}
                        unit={unitOf(spec.unit)}
                        info={field(term, spec.key)}
                        commit={(expression) => setField(index, spec.key, expression)} />
                {/each}
            </div>
            <button
                type="button"
                class="text-faint hover:bg-danger-soft hover:text-danger mt-5 rounded p-1.5"
                aria-label="Remove {termNames[term.type]} term"
                onclick={() => send(sources.filter((_, other) => other !== index))}>
                <Icon icon={trash} class="size-4" />
            </button>
        </div>
    {:else}
        <p class="text-xs text-faint">None: the response does not depend on frequency.</p>
    {/each}
</section>
