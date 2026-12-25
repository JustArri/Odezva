<script lang="ts">
    import type { NodeInfo, NodePatch, Place, ProjectDetails } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { anchorNames, nodeChoices } from '$lib/anchors';
    import { nodeOf } from '$lib/nodes';
    import { ancestors } from '$lib/transform';
    import { ui } from '$lib/state/ui.svelte';
    import Help from './Help.svelte';

    let {
        details,
        target,
        commit
    }: {
        details: ProjectDetails;
        target: NodeInfo;
        /** Sends the change; throws with the server's message. */
        commit: (patch: NodePatch) => Promise<unknown>;
    } = $props();

    /** Folded unless opened, but on placed and top-level nodes. */
    const open = $derived(ui.cardOpen('place', !target.place && !target.top_level));
    const place = $derived(target.place ?? null);
    const on = $derived(place && typeof place.on.node === 'number' ? place.on.node : null);
    const onNode = $derived(nodeOf(details, on));
    /** What it may go on: not itself, what it holds or what holds it. */
    const choices = $derived(
        nodeChoices(details).filter(
            (choice) =>
                choice.id !== target.id &&
                !ancestors(details, nodeOf(details, choice.id)?.parent).some(
                    (holder) => holder.id === target.id
                ) &&
                !ancestors(details, target.parent).some((holder) => holder.id === choice.id)
        )
    );
    const targetNames = $derived(onNode ? anchorNames(details, onNode) : []);
    const ownNames = $derived(anchorNames(details, target));
    const unplaced = $derived((!!place || !!target.top_level) && !target.placed_map);

    let error = $state<string | null>(null);

    async function send(patch: NodePatch) {
        error = null;
        try {
            await commit(patch);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const setPlace = (next: Place | null) => send({ place: next });

    function setNode(value: string) {
        if (!value) return setPlace(null);
        setPlace({ on: { node: Number(value), at: place?.on.at ?? 'z_max' }, by: place?.by });
    }
</script>

<section class="grid gap-2">
    <div class="flex items-center gap-2">
        <button
            type="button"
            class="flex items-center gap-2 text-left"
            aria-expanded={open}
            onclick={() => ui.setCardOpen('place', !open)}>
            <span class="font-semibold">{open ? '▾' : '▸'} Place</span>
            <span class="text-muted text-xs">
                {[place ? 'on an anchor' : '', target.top_level ? 'top level' : '']
                    .filter(Boolean)
                    .join(', ') || 'in its parent'}
            </span>
        </button>
        <Help title="Place">
            <ul>
                <li>
                    On an anchor, by one of its own features: that feature faces the anchor's, at
                    the same point, and it follows when the target moves or resizes.
                </li>
                <li>
                    As a work plane, without its own feature: its x, y and z go along the anchor's
                    u, v and w.
                </li>
                <li>
                    Its transform then moves and turns it in the anchor's frame: z is out of the
                    face.
                </li>
                <li>
                    Top level: no transform of the nodes it is in applies, and copy nodes leave it
                    one. It stays in its group for order, switching and tags.
                </li>
            </ul>
        </Help>
    </div>
    {#if open}
        <div class="grid grid-cols-2 gap-3">
            <label class="grid min-w-0 gap-1 text-xs">
                <span class="text-muted">On</span>
                <select
                    class="input w-full min-w-0"
                    value={on == null ? '' : String(on)}
                    onchange={(event) => setNode(event.currentTarget.value)}>
                    <option value="">Nothing: its transform alone</option>
                    {#each choices as choice (choice.id)}
                        <option value={String(choice.id)}>{choice.path}</option>
                    {/each}
                </select>
            </label>
            {#if place && on != null}
                <label class="grid min-w-0 gap-1 text-xs">
                    <span class="text-muted">At</span>
                    <select
                        class="input w-full min-w-0"
                        value={place.on.at ?? ''}
                        onchange={(event) =>
                            setPlace({
                                ...place,
                                on: { node: on, at: event.currentTarget.value || null }
                            })}>
                        <option value="">Origin</option>
                        {#each targetNames as name (name)}
                            <option value={name}>{name}</option>
                        {/each}
                    </select>
                </label>
                <label class="grid min-w-0 gap-1 text-xs">
                    <span class="text-muted">By its own</span>
                    <select
                        class="input w-full min-w-0"
                        value={place.by ?? ''}
                        onchange={(event) =>
                            setPlace({ ...place, by: event.currentTarget.value || null })}>
                        <option value="">Work plane</option>
                        {#each ownNames as name (name)}
                            <option value={name}>{name}</option>
                        {/each}
                    </select>
                </label>
            {/if}
            <label class="flex items-center gap-2 self-end text-xs">
                <input
                    type="checkbox"
                    checked={!!target.top_level}
                    onchange={(event) => send({ top_level: event.currentTarget.checked })} />
                Top level
            </label>
        </div>
        {#if unplaced}
            <p class="text-warn text-xs">Not placed yet: see the model's issues.</p>
        {/if}
    {/if}
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
</section>
