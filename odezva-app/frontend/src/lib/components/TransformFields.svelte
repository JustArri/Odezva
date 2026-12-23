<script lang="ts">
    import type {
        ExprInfo,
        TransformExprInfo,
        TransformString
    } from '$lib/generated/editor/models';
    import { toSource } from '$lib/source';
    import {
        affineOf,
        applyLinear,
        transformSource,
        transformValues,
        type XZ
    } from '$lib/transform';
    import ExprInput from './ExprInput.svelte';
    import Help from './Help.svelte';
    import { ui } from '$lib/state/ui.svelte';

    let {
        transform,
        unit,
        flat,
        space = false,
        center,
        commit
    }: {
        transform: TransformExprInfo | undefined;
        /** The project's length unit. */
        unit: string;
        /** 2D: x and z, and rotation. 1D: z only. */
        flat: boolean;
        /** 3D: x, y and z, and rotation about an axis. */
        space?: boolean;
        /** The middle of what it transforms, before the transform, for “pivot to middle”. */
        center: XZ | null;
        /** Sends the whole new transform; throws with the server's message. */
        commit: (transform: TransformString) => Promise<unknown>;
    } = $props();

    /** Folded unless opened: most nodes need no transform. */
    const open = $derived(ui.cardOpen('transform', true));
    const source = $derived(toSource(transform ?? {}) as TransformString);
    const absent: ExprInfo = { expression: '', value: { kind: 'unevaluated' } };
    const or = (info: ExprInfo | null | undefined) => info ?? absent;
    const identity = $derived(Object.keys(source).length === 0);

    /** Sets one part; an empty value removes it, and its group when that empties. */
    function set(group: 'translate' | 'scale' | 'origin' | 'rotate', axis?: 'x' | 'y' | 'z') {
        return (expression: string) => {
            const next = JSON.parse(JSON.stringify(source)) as Record<string, unknown>;
            const empty = expression.trim() === '';
            if (!axis) {
                if (empty) delete next[group];
                else next[group] = expression;
            } else {
                const part = { ...((next[group] as Record<string, string>) ?? {}) };
                if (empty) delete part[axis];
                else part[axis] = expression;
                // A point needs every axis of the project: fill the other with its neutral value.
                if (!empty && group !== 'scale' && space) {
                    for (const other of ['x', 'y', 'z']) part[other] ??= '0';
                } else if (!empty && group !== 'scale' && flat) {
                    const other = axis === 'x' ? 'z' : 'x';
                    part[other] ??= '0';
                }
                if (Object.keys(part).length) next[group] = part;
                else delete next[group];
            }
            return commit(next as TransformString);
        };
    }

    /** The axis rotations turn about; y, the 2D plane's normal, is left out. */
    function setAxis(axis: 'x' | 'y' | 'z') {
        const next = { ...source };
        if (axis === 'y') delete next.axis;
        else next.axis = axis;
        return commit(next);
    }

    /**
     * Moves the pivot to the middle without moving anything: the translation
     * takes up the difference.
     */
    function pivotToMiddle() {
        const values = transformValues(transform);
        if (!values || !center) return;
        const map = affineOf({ ...values, translate: [0, 0], origin: [0, 0] });
        const shift: XZ = [values.origin[0] - center[0], values.origin[1] - center[1]];
        const turned = applyLinear(map, shift);
        return commit(
            transformSource(
                {
                    ...values,
                    origin: center,
                    translate: [
                        values.translate[0] + shift[0] - turned[0],
                        values.translate[1] + shift[1] - turned[1]
                    ]
                },
                flat
            )
        );
    }
</script>

<section class="grid gap-2">
    <div class="flex items-center gap-2">
        <button
            type="button"
            class="flex items-center gap-2 text-left"
            aria-expanded={open}
            onclick={() => ui.setCardOpen('transform', !open)}>
            <span class="font-semibold">{open ? '▾' : '▸'} Transform</span>
            <span class="text-muted text-xs">{identity ? 'none' : open ? '' : 'set'}</span>
        </button>
        <Help title="Transform">
            <ul>
                <li>Scales{flat || space ? ' and rotates' : ''} about the pivot, then moves.</li>
                <li>A negative scale mirrors.</li>
                <li>Empty means none{flat ? '; angles turn counterclockwise' : ''}.</li>
                <li>Values must be constant, but for copy indices in copy nodes.</li>
            </ul>
        </Help>
        <div class="ml-auto flex gap-1">
            {#if center}
                <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    title="Put the pivot in the middle without moving anything"
                    onclick={pivotToMiddle}>
                    Pivot to middle
                </button>
            {/if}
            <button
                type="button"
                class="btn btn-ghost btn-sm"
                disabled={identity}
                onclick={() => commit({})}>
                Reset
            </button>
        </div>
    </div>
    {#if open}
        {#if space}
            <div class="grid grid-cols-3 gap-3">
                {#each ['x', 'y', 'z'] as const as axis (axis)}
                    <ExprInput
                        label="Move {axis}"
                        {unit}
                        info={or(transform?.translate?.[axis])}
                        commit={set('translate', axis)} />
                {/each}
                <ExprInput
                    label="Rotate"
                    unit="°"
                    info={or(transform?.rotate)}
                    commit={set('rotate')} />
                <label class="col-span-2 flex flex-col gap-1">
                    <span class="label">About</span>
                    <select
                        class="control"
                        value={transform?.axis ?? 'y'}
                        onchange={(event) => setAxis(event.currentTarget.value as 'x' | 'y' | 'z')}>
                        <option value="x">x: +y towards +z</option>
                        <option value="y">y: +x towards +z</option>
                        <option value="z">z: +x towards +y</option>
                    </select>
                </label>
                {#each ['x', 'y', 'z'] as const as axis (axis)}
                    <ExprInput
                        label="Scale {axis}"
                        info={or(transform?.scale?.[axis])}
                        commit={set('scale', axis)} />
                {/each}
                {#each ['x', 'y', 'z'] as const as axis (axis)}
                    <ExprInput
                        label="Pivot {axis}"
                        {unit}
                        info={or(transform?.origin?.[axis])}
                        commit={set('origin', axis)} />
                {/each}
            </div>
        {:else if flat}
            <div class="grid grid-cols-2 gap-3">
                <ExprInput
                    label="Move x"
                    {unit}
                    info={or(transform?.translate?.x)}
                    commit={set('translate', 'x')} />
                <ExprInput
                    label="Move z"
                    {unit}
                    info={or(transform?.translate?.z)}
                    commit={set('translate', 'z')} />
                <ExprInput
                    label="Rotate"
                    unit="°"
                    info={or(transform?.rotate)}
                    commit={set('rotate')} />
                <div></div>
                <ExprInput
                    label="Scale x"
                    info={or(transform?.scale?.x)}
                    commit={set('scale', 'x')} />
                <ExprInput
                    label="Scale z"
                    info={or(transform?.scale?.z)}
                    commit={set('scale', 'z')} />
                <ExprInput
                    label="Pivot x"
                    {unit}
                    info={or(transform?.origin?.x)}
                    commit={set('origin', 'x')} />
                <ExprInput
                    label="Pivot z"
                    {unit}
                    info={or(transform?.origin?.z)}
                    commit={set('origin', 'z')} />
            </div>
        {:else}
            <div class="grid grid-cols-3 gap-3">
                <ExprInput
                    label="Move z"
                    {unit}
                    info={or(transform?.translate?.z)}
                    commit={set('translate', 'z')} />
                <ExprInput
                    label="Scale z"
                    info={or(transform?.scale?.z)}
                    commit={set('scale', 'z')} />
                <ExprInput
                    label="Pivot z"
                    {unit}
                    info={or(transform?.origin?.z)}
                    commit={set('origin', 'z')} />
            </div>
        {/if}
    {/if}
</section>
