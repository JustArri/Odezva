<script lang="ts">
    import Help from './Help.svelte';
    import type { NodeRef, PointExprInfo, PointString } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { anchorNames, nodeChoices, offsetsFor, placePoint } from '$lib/anchors';
    import { constant } from '$lib/geometry';
    import { nodeOf } from '$lib/nodes';
    import { boardOf } from '$lib/boards';
    import { axesOf } from '$lib/points';
    import { axisIndex, type Vec3 } from '$lib/solids';
    import { projectContext } from '$lib/state/context';

    let {
        point,
        parent,
        label = 'Anchor',
        commit
    }: {
        point: PointExprInfo;
        /** The node the point's owner is in, whose frame an unanchored point uses. */
        parent: NodeRef | null | undefined;
        label?: string;
        commit: (point: PointString) => Promise<unknown>;
    } = $props();

    const project = projectContext();
    const details = $derived(project()!.details!);
    const choices = $derived(nodeChoices(details));
    const anchored = $derived(
        point.anchor && typeof point.anchor.node === 'number' ? point.anchor.node : null
    );
    const node = $derived(nodeOf(details, anchored));
    const names = $derived(node ? anchorNames(details, node) : []);
    const owner = $derived(typeof parent === 'number' ? parent : null);

    let error = $state<string | null>(null);

    const format = (value: number) => String(Number(value.toPrecision(9)));

    async function send(next: PointString) {
        error = null;
        try {
            await commit(next);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    /** Anchors at the node's feature, or frees the point where it is now. */
    function setNode(value: string) {
        const chosen = value ? nodeOf(details, Number(value)) : null;
        // A part's pads are its board's anchors: its first pad, then any.
        const board = chosen?.kind === 'board_part' ? boardOf(details, chosen) : null;
        if (chosen && board) return send({ anchor: { node: board.id, at: `${chosen.name}.1` } });
        if (value) return send({ anchor: { node: Number(value), at: null } });
        const placed = placePoint(details, point, owner);
        const world = placed
            ? (['x', 'y', 'z'] as const).map((axis) =>
                  placed[axis] ? (constant(placed[axis]!.value) ?? 0) : 0
              )
            : null;
        const local = world ? offsetsFor(details, {}, owner, world as Vec3) : null;
        const axes = axesOf(details.domain.dimension);
        send(
            Object.fromEntries(
                axes.map((axis) => [axis, local ? format(local[axisIndex[axis]]) : '0'])
            )
        );
    }

    function setAt(value: string) {
        if (anchored == null) return;
        const { anchor: _, ...offsets } = point;
        void _;
        const source: PointString = Object.fromEntries(
            Object.entries(offsets).map(([axis, info]) => [axis, info?.expression ?? '0'])
        );
        send({ ...source, anchor: { node: anchored, at: value || null } });
    }
</script>

<div class="grid gap-1">
    <div class="grid grid-cols-2 gap-3">
        <label class="grid gap-1 text-xs">
            <span class="text-muted">{label}</span>
            <select
                class="input"
                value={anchored == null ? '' : String(anchored)}
                onchange={(event) => setNode(event.currentTarget.value)}>
                <option value="">None: coordinates</option>
                {#each choices as choice (choice.id)}
                    <option value={String(choice.id)}>{choice.path}</option>
                {/each}
            </select>
        </label>
        {#if anchored != null}
            <label class="grid gap-1 text-xs">
                <span class="text-muted flex items-center gap-1">
                    At
                    <Help title="Anchor">
                        <p>
                            The point sits at this place of the anchor node, with the offsets below
                            from it in the place's frame: z out of a face, x and y across it. It
                            moves, turns and resizes with the node. A board's pads are its anchors,
                            by reference and number (C1.1, or C1.1@B.Cu dropped to another copper
                            layer): choosing a part picks its board at its pad 1.
                        </p>
                    </Help>
                </span>
                <select
                    class="input"
                    value={point.anchor?.at ?? ''}
                    onchange={(event) => setAt(event.currentTarget.value)}>
                    <option value="">Origin</option>
                    {#each names as name (name)}
                        <option value={name}>{name}</option>
                    {/each}
                </select>
            </label>
        {/if}
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
</div>
