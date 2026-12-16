<script lang="ts">
    import type { PointExprInfo, PointString } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import ExprInput from './ExprInput.svelte';

    let {
        flat,
        unit,
        position,
        end,
        commitPosition,
        commitEnd
    }: {
        /** Whether the project is 2D. */
        flat: boolean;
        unit: string;
        position: PointExprInfo;
        /** In 2D, the other end of an edge in the plane. */
        end: PointExprInfo | null | undefined;
        commitPosition: (point: PointString) => Promise<unknown>;
        commitEnd: (point: PointString | null) => Promise<unknown>;
    } = $props();

    const source = (point: PointExprInfo): PointString =>
        flat
            ? { x: point.x?.expression ?? '0', z: point.z?.expression ?? '0' }
            : { z: point.z?.expression ?? '0' };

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
    <div class="grid grid-cols-2 gap-3">
        {#if flat}
            <ExprInput
                label="x"
                {unit}
                info={position.x!}
                commit={(x) => commitPosition({ ...source(position), x })} />
        {/if}
        <ExprInput
            label="z"
            {unit}
            info={position.z!}
            commit={(z) => commitPosition({ ...source(position), z })} />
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
</div>
