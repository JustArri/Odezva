<script lang="ts">
    import type {
        Dimension,
        NodeRef,
        PlacingPatch,
        PointExprInfo,
        PointString
    } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { axesOf, pointSource } from '$lib/points';
    import AnchorField from './AnchorField.svelte';
    import ExprInput from './ExprInput.svelte';
    import ParentField from './ParentField.svelte';

    let {
        dimension,
        unit,
        position,
        end,
        parent,
        gap,
        commitPosition,
        commitEnd,
        commitPlacing
    }: {
        dimension: Dimension;
        unit: string;
        position: PointExprInfo;
        /** In 2D, the other end of an edge in the plane; in 3D, of the path. */
        end: PointExprInfo | null | undefined;
        commitPosition: (point: PointString) => Promise<unknown>;
        commitEnd: (point: PointString | null) => Promise<unknown>;
        /** The node its points are in, if any. */
        parent?: NodeRef | null;
        /** Whether it spans the gap between the faces its ends anchor to. */
        gap?: boolean;
        commitPlacing?: (patch: PlacingPatch) => Promise<unknown>;
    } = $props();

    const onFace = (point: PointExprInfo | null | undefined) => !!point?.anchor?.at;
    const canGap = $derived(dimension !== 'one' && onFace(position) && onFace(end));
    const tied = (point: PointExprInfo | null | undefined) => !!point?.anchor || parent != null;
    const axisLabel = (point: PointExprInfo | null | undefined, text: string) =>
        tied(point) ? `${text} (offset)` : text;

    async function setGap(on: boolean) {
        error = null;
        try {
            if (on) {
                // A gap's ends are the faces alone.
                await commitPosition({ anchor: position.anchor });
                if (end) await commitEnd({ anchor: end.anchor });
            }
            await commitPlacing?.({ gap: on });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const flat = $derived(dimension === 'two');
    const solid = $derived(dimension === 'three');
    const axes = $derived(axesOf(dimension));
    const source = (point: PointExprInfo): PointString => pointSource(point, dimension);

    let error = $state<string | null>(null);

    async function setEdge(on: boolean) {
        error = null;
        try {
            if (!on) {
                await commitEnd(null);
                return;
            }
            // One length unit along x, to start from.
            const start = source(position);
            await commitEnd({ ...start, x: `${start.x ?? '0'} + 1` });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<div class="grid gap-2">
    {#if commitPlacing}
        <ParentField {parent} commit={commitPlacing} />
    {/if}
    <AnchorField point={position} {parent} label="Anchor" commit={commitPosition} />
    {#if !gap}
        <div class="grid gap-3 {axes.length === 3 ? 'grid-cols-3' : 'grid-cols-2'}">
            {#each axes as axis (axis)}
                <ExprInput
                    label={axisLabel(position, axis)}
                    {unit}
                    info={position[axis]}
                    commit={(value) => commitPosition({ ...source(position), [axis]: value })} />
            {/each}
        </div>
    {/if}
    {#if flat}
        <label class="flex items-center gap-2">
            <input
                type="checkbox"
                checked={!!end}
                onchange={(event) => setEdge(event.currentTarget.checked)} />
            <span>Edge in the plane, to an end</span>
        </label>
        {#if end}
            {@const target = end}
            <AnchorField point={target} {parent} label="End anchor" commit={commitEnd} />
            {#if !gap}
                <div class="grid grid-cols-2 gap-3">
                    <ExprInput
                        label={axisLabel(target, 'End x')}
                        {unit}
                        info={target.x}
                        commit={(x) => commitEnd({ ...source(target), x })} />
                    <ExprInput
                        label={axisLabel(target, 'End z')}
                        {unit}
                        info={target.z}
                        commit={(z) => commitEnd({ ...source(target), z })} />
                </div>
            {/if}
        {/if}
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}
        {@render gapSwitch()}
        <p class="text-muted text-xs">
            In 2D, without an end it spans an edge along y through the point, E along y (TE_y): a
            line whose RLC values hold for 1 m of it, or an array of diodes, circuits or sources of
            the pitch in series along y. With an end it spans the grid's edges from the point to the
            end, along x or z, E in the plane (TM_y): a strip along y whose RLC values hold for 1 m
            of it, or an array of the pitch side by side. A diode, a circuit or a source at 0° runs
            from the point to the end (or along +y), at 180° the other way.
        </p>
    {/if}
    {#if solid}
        <h4 class="text-muted text-xs font-semibold">End</h4>
        {#if end}
            {@const target = end}
            <AnchorField point={target} {parent} label="End anchor" commit={commitEnd} />
            {#if !gap}
                <div class="grid grid-cols-3 gap-3">
                    {#each axes as axis (axis)}
                        <ExprInput
                            label={axisLabel(target, `End ${axis}`)}
                            {unit}
                            info={target[axis]}
                            commit={(value) => commitEnd({ ...source(target), [axis]: value })} />
                    {/each}
                </div>
            {/if}
        {:else}
            <button
                type="button"
                class="btn btn-secondary justify-self-start"
                onclick={() => {
                    const start = source(position);
                    error = null;
                    commitEnd({ ...start, z: `${start.z ?? '0'} + 1` }).catch(
                        (failure) => (error = errorMessage(failure))
                    );
                }}>
                Give it an end
            </button>
        {/if}
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}
        {@render gapSwitch()}
        <p class="text-muted text-xs">
            In 3D it spans a path of the grid's edges from the point to the end, along x, then y,
            then z; both snap to mesh lines, which the mesh puts through them. Its device sits on
            the path's middle edge and the rest is a perfect wire, as a discrete edge port is: RLC
            values and a port's impedance hold for the device itself, and a diode, a circuit or a
            source at 0° runs from the point to the end, at 180° the other way. The path may run
            along the domain's faces, but not its device on an electric or open one.
        </p>
    {/if}
</div>

{#snippet gapSwitch()}
    {#if canGap || gap}
        <label class="flex items-center gap-2">
            <input
                type="checkbox"
                checked={!!gap}
                disabled={!commitPlacing}
                onchange={(event) => setGap(event.currentTarget.checked)} />
            <span>Span the gap between the two faces</span>
        </label>
        <p class="text-muted text-xs">
            Its ends sit in the middle of where the faces overlap, one on each, and follow them as
            the geometry changes. Both faces must be flat and parallel.
        </p>
    {/if}
{/snippet}
