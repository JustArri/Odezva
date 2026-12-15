<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import search from '@iconify-icons/lucide/search';
    import * as api from '$lib/generated/api';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const parameters = $derived(store.details?.parameters ?? []);
    let filter = $state('');
    const shown = $derived.by(() => {
        const needle = filter.trim().toLowerCase();
        if (!needle) return parameters;
        return parameters.filter(
            (parameter) =>
                parameter.name.toLowerCase().includes(needle) ||
                parameter.expression.toLowerCase().includes(needle) ||
                parameter.description.toLowerCase().includes(needle)
        );
    });
    const errors = $derived(
        parameters.filter((parameter) => parameter.value.kind === 'error').length
    );

    let name = $state('');
    let expression = $state('');
    let description = $state('');
    let adding = $state(false);
    let addError = $state<string | null>(null);
    let nameInput: HTMLInputElement;

    async function add(event: SubmitEvent) {
        event.preventDefault();
        adding = true;
        addError = null;
        try {
            await api.createParameter(store.id, {
                name: name.trim(),
                expression,
                description
            });
            name = '';
            expression = '';
            description = '';
            nameInput.focus();
        } catch (failure) {
            addError = errorMessage(failure);
        } finally {
            adding = false;
        }
    }

    async function remove(id: number, parameterName: string) {
        const answer = await ask(
            `Delete parameter ‘${parameterName}’?`,
            'Expressions that use it will report it as unresolved until it is defined again.',
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer !== 'delete') return;
        try {
            await api.deleteParameter(store.id, id);
        } catch (failure) {
            await ask('Could not delete', errorMessage(failure), []);
        }
    }

    const update = (
        id: number,
        fields: { name?: string; expression?: string; description?: string }
    ) => api.updateParameter(store.id, id, fields);
</script>

<div class="flex max-w-5xl flex-col gap-4 p-6">
    <div class="flex items-center gap-3">
        <h2 class="text-base font-semibold">Parameters</h2>
        <span class="label">
            {parameters.length}
            {parameters.length === 1 ? 'parameter' : 'parameters'}
            {#if errors}
                · <span class="text-danger">{errors} with errors</span>
            {/if}
        </span>
        <label class="control-box ml-auto flex h-8 w-64 items-center gap-1.5 px-2">
            <Icon icon={search} class="text-faint size-3.5" />
            <input
                class="min-w-0 flex-1 bg-transparent py-1 outline-none"
                placeholder="Filter"
                aria-label="Filter parameters"
                bind:value={filter}
                onkeydown={(event) => {
                    if (event.key === 'Escape') filter = '';
                }} />
        </label>
    </div>

    <p class="text-muted max-w-3xl">
        Plain numbers without units: a field that uses one reads it in that field's unit. Renaming a
        parameter rewrites the expressions that use it.
    </p>

    <table class="w-full table-fixed border-collapse">
        <colgroup>
            <col class="w-48" />
            <col />
            <col class="w-[30%]" />
            <col class="w-12" />
        </colgroup>
        <thead>
            <tr class="border-line text-muted border-b text-left text-xs">
                <th class="px-2 py-1.5 font-medium">Name</th>
                <th class="px-2 py-1.5 font-medium">Expression</th>
                <th class="px-2 py-1.5 font-medium">Description</th>
                <th></th>
            </tr>
        </thead>
        <tbody>
            {#each shown as parameter (parameter.id)}
                <tr class="group border-line hover:bg-hover/40 border-b align-top">
                    <td class="px-1 py-1">
                        <TextCell
                            label="Name of {parameter.name}"
                            mono
                            value={parameter.name}
                            commit={(value) => update(parameter.id, { name: value.trim() })} />
                    </td>
                    <td class="px-1 py-1">
                        <ExprInput
                            info={parameter}
                            exclude={parameter.name}
                            commit={(value) => update(parameter.id, { expression: value })} />
                    </td>
                    <td class="px-1 py-1">
                        <TextCell
                            label="Description of {parameter.name}"
                            placeholder="—"
                            value={parameter.description}
                            commit={(value) => update(parameter.id, { description: value })} />
                    </td>
                    <td class="px-1 py-1 text-right">
                        <button
                            type="button"
                            class="text-faint hover:bg-danger-soft hover:text-danger rounded p-1.5 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100"
                            aria-label="Delete {parameter.name}"
                            title="Delete"
                            onclick={() => remove(parameter.id, parameter.name)}>
                            <Icon icon={trash} class="size-4" />
                        </button>
                    </td>
                </tr>
            {:else}
                <tr>
                    <td colspan="4" class="px-2 py-4 text-muted">
                        {parameters.length
                            ? 'No parameter matches the filter.'
                            : 'No parameters yet.'}
                    </td>
                </tr>
            {/each}
        </tbody>
        <tfoot>
            <tr class="align-top">
                <td class="px-1 pt-3">
                    <input
                        bind:this={nameInput}
                        form="new-parameter"
                        class="control w-full font-mono text-[13px]"
                        placeholder="name"
                        aria-label="New parameter name"
                        spellcheck="false"
                        autocomplete="off"
                        bind:value={name} />
                </td>
                <td class="px-1 pt-3">
                    <input
                        form="new-parameter"
                        class="control w-full font-mono text-[13px]"
                        placeholder="expression, e.g. 2 * w"
                        aria-label="New parameter expression"
                        spellcheck="false"
                        autocomplete="off"
                        bind:value={expression} />
                </td>
                <td class="px-1 pt-3">
                    <input
                        form="new-parameter"
                        class="control w-full"
                        placeholder="description"
                        aria-label="New parameter description"
                        bind:value={description} />
                </td>
                <td class="px-1 pt-3 text-right">
                    <button
                        type="submit"
                        form="new-parameter"
                        class="btn btn-primary size-8 px-0"
                        title="Add the parameter (Enter)"
                        aria-label="Add the parameter"
                        disabled={adding || !name.trim() || !expression.trim()}>
                        <Icon icon={plus} class="size-4" />
                    </button>
                </td>
            </tr>
        </tfoot>
    </table>

    <form id="new-parameter" onsubmit={add}></form>
    {#if addError}
        <p class="text-danger -mt-2 text-xs">{addError}</p>
    {/if}
</div>
