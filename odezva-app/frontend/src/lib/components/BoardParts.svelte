<script lang="ts">
    import type {
        BoardView,
        ElementInfo,
        PartModelInfo,
        ProjectDetails
    } from '$lib/generated/editor/models';
    import type { BoardInfo } from '$lib/boards';
    import * as api from '$lib/generated/editor/api';
    import { ok } from '$lib/api/fetch';
    import { isIdeal, matchFiles, modelState, pickModelFiles } from '$lib/partModels';
    import Help from './Help.svelte';
    import TextCell from './TextCell.svelte';

    let {
        projectId,
        details,
        board,
        view
    }: {
        projectId: string;
        details: ProjectDetails;
        board: BoardInfo;
        view: BoardView | null;
    } = $props();

    let error = $state<string | null>(null);
    let notice = $state<string | null>(null);

    const models = $derived<PartModelInfo[]>(details.part_models ?? []);

    /** The board's parts with an element, in the order of its part nodes. */
    const rows = $derived.by(() => {
        const parts = details.geometry.find(
            (node) => node.parent === board.id && node.kind === 'board_parts'
        );
        if (!parts) return [];
        return details.geometry
            .filter((node) => node.parent === parts.id && node.kind === 'board_part')
            .flatMap((part) => {
                const element = details.elements.find(
                    (element) => element.parent === part.id && element.name === part.name
                );
                if (!element) return [];
                const footprint = view?.footprints.find((f) => f.reference === part.name);
                return [{ part, element, value: footprint?.value ?? '' }];
            });
    });
    const numbers = $derived([
        ...new Set(rows.map((row) => row.element.model).filter((n): n is string => !!n))
    ]);
    const ideal = $derived(rows.filter((row) => isIdeal(modelState(row.element, models))).length);

    async function attempt(action: () => Promise<unknown>) {
        error = null;
        notice = null;
        try {
            await action();
        } catch (failure) {
            error = failure instanceof Error ? failure.message : String(failure);
        }
    }

    const setNumber = (element: ElementInfo, text: string) =>
        api.updateElement(projectId, element.id, { model: text.trim() || null }).then(ok);

    const setModel = (number: string, file: { name: string; content: string }) =>
        api
            .setPartModel(projectId, number, { file_name: file.name, content: file.content })
            .then(ok);

    /** One file for `number`. */
    const pickFor = (number: string) =>
        attempt(async () => {
            const [file] = await pickModelFiles(false);
            if (file) await setModel(number, file);
        });

    /** Several files, each for the part number its name is. */
    const pickMany = () =>
        attempt(async () => {
            const files = await pickModelFiles(true);
            if (!files.length) return;
            const { matched, unmatched } = matchFiles(files, numbers);
            for (const { file, number } of matched) await setModel(number, file);
            if (unmatched.length)
                notice = `No part number is named as ${unmatched.map((f) => f.name).join(', ')}: pick it on its part's row.`;
        });

    const remove = (number: string) =>
        attempt(async () => ok(await api.deletePartModel(projectId, number)));

    const band = (model: PartModelInfo) =>
        model.band
            ? `${+(model.band[0] / 1e9).toPrecision(3)}–${+(model.band[1] / 1e9).toPrecision(3)} GHz`
            : '';
</script>

{#if rows.length}
    <div class="grid gap-2">
        <div class="flex items-center gap-2">
            <span class="label flex items-center gap-1">
                Parts
                <Help title="Parts and their models">
                    <p>
                        Each two-pad resistor, inductor and capacitor runs as its maker's
                        measurement when the project has a model of its part number: an S-parameter
                        file, one-port or two-port, measured with the part in series or in shunt.
                    </p>
                    <p>
                        A diode takes its parameters from its maker's SPICE model, a
                        <code>.model … D(…)</code>
                        line, else from its
                        <code>Sim.Params</code>
                        .
                    </p>
                    <p>
                        The part number comes from the footprint's MPN field, else its
                        <code>Sim.Name</code>
                        , or is typed here. One model serves every part of that number. A part without
                        a model runs on its ideal value, a diode on SPICE's default parameters, and the
                        model's warnings list it.
                    </p>
                    <p>
                        Picking several files matches each to the part number its name is, as
                        <code>GRM1555C1H100JA01.s2p</code>
                        .
                    </p>
                </Help>
            </span>
            <span class="text-muted text-xs">
                {ideal ? `${ideal} of ${rows.length} ideal` : 'none ideal'}
            </span>
            <button
                type="button"
                class="btn btn-sm text-accent hover:bg-hover ml-auto"
                disabled={!numbers.length}
                title={numbers.length
                    ? 'Pick S-parameter files or SPICE models named by their part numbers'
                    : 'No part has a part number yet'}
                onclick={pickMany}>
                Load models…
            </button>
        </div>
        <ul class="grid gap-2 text-xs">
            {#each rows as row (row.element.id)}
                {@const state = modelState(row.element, models)}
                <li class="grid gap-1">
                    <div class="flex items-center gap-2">
                        <span class="w-8 shrink-0 font-medium">{row.part.name}</span>
                        <span
                            class="text-muted w-12 shrink-0 truncate tabular-nums"
                            title={row.value}>
                            {row.value}
                        </span>
                        <div class="min-w-0 flex-1">
                            <TextCell
                                mono
                                label="{row.part.name}'s part number"
                                placeholder="no part number"
                                value={row.element.model ?? ''}
                                commit={(text) => setNumber(row.element, text)} />
                        </div>
                    </div>
                    <div class="flex flex-wrap items-center gap-x-2 pl-10">
                        {#if state.kind === 'measured'}
                            <span
                                class="min-w-0 truncate"
                                title="{state.model.file_name}: measured in {state.model
                                    .measured}, {band(state.model)}">
                                measured · {state.model.file_name}
                            </span>
                        {:else if state.kind === 'spice'}
                            <span
                                class="min-w-0 truncate"
                                title="{state.model.file_name}: SPICE model {state.model.diode
                                    ?.name}">
                                SPICE · {state.model.file_name}
                            </span>
                        {:else if state.kind === 'unusable'}
                            <span class="text-warning min-w-0 truncate" title={state.reason}>
                                ideal · {state.model.file_name} not usable
                            </span>
                        {:else if state.kind === 'own'}
                            <span class="text-muted" title="The SPICE parameters on its element">
                                its own parameters
                            </span>
                        {:else}
                            <span class="text-muted">ideal</span>
                        {/if}
                        {#if row.element.model}
                            {@const number = row.element.model}
                            <button
                                type="button"
                                class="btn btn-sm text-accent hover:bg-hover"
                                title="Pick the S-parameter file or SPICE model of {number}"
                                onclick={() => pickFor(number)}>
                                File…
                            </button>
                            {#if state.kind === 'measured' || state.kind === 'spice' || state.kind === 'unusable'}
                                <button
                                    type="button"
                                    class="btn btn-sm hover:bg-hover"
                                    title="Remove the model of {number}: its parts run ideal"
                                    onclick={() => remove(number)}>
                                    Remove
                                </button>
                            {/if}
                        {/if}
                    </div>
                </li>
            {/each}
        </ul>
        {#if notice}
            <p class="text-muted text-xs">{notice}</p>
        {/if}
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}
    </div>
{/if}
