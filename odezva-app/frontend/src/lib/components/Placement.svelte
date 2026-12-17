<script lang="ts">
    import type { Dimension, PointExprInfo, PointString } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { axesOf, pointSource } from '$lib/points';
    import ExprInput from './ExprInput.svelte';

    let {
        dimension,
        unit,
        position,
        end,
        commitPosition,
        commitEnd
    }: {
        dimension: Dimension;
        unit: string;
        position: PointExprInfo;
        /** In 2D, the other end of an edge in the plane; in 3D, of the path. */
        end: PointExprInfo | null | undefined;
        commitPosition: (point: PointString) => Promise<unknown>;
        commitEnd: (point: PointString | null) => Promise<unknown>;
    } = $props();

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
            await commitEnd({ x: `${start.x} + 1`, z: start.z });
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

<div class="grid gap-2">
    <div class="grid gap-3 {axes.length === 3 ? 'grid-cols-3' : 'grid-cols-2'}">
        {#each axes as axis (axis)}
            <ExprInput
                label={axis}
                {unit}
                info={position[axis]!}
                commit={(value) => commitPosition({ ...source(position), [axis]: value })} />
        {/each}
    </div>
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
            <div class="grid grid-cols-2 gap-3">
                <ExprInput
                    label="End x"
                    {unit}
                    info={target.x!}
                    commit={(x) => commitEnd({ ...source(target), x })} />
                <ExprInput
                    label="End z"
                    {unit}
                    info={target.z!}
                    commit={(z) => commitEnd({ ...source(target), z })} />
            </div>
        {/if}
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}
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
            <div class="grid grid-cols-3 gap-3">
                {#each axes as axis (axis)}
                    <ExprInput
                        label="End {axis}"
                        {unit}
                        info={target[axis]!}
                        commit={(value) => commitEnd({ ...source(target), [axis]: value })} />
                {/each}
            </div>
        {:else}
            <button
                type="button"
                class="btn btn-secondary justify-self-start"
                onclick={() => {
                    const start = source(position);
                    error = null;
                    commitEnd({ ...start, z: `${start.z} + 1` }).catch(
                        (failure) => (error = errorMessage(failure))
                    );
                }}>
                Give it an end
            </button>
        {/if}
        {#if error}
            <p class="text-danger text-xs">{error}</p>
        {/if}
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
