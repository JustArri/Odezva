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

    let {
        transform,
        unit,
        flat,
        center,
        commit
    }: {
        transform: TransformExprInfo | undefined;
        /** The project's length unit. */
        unit: string;
        /** 2D: x and z, and rotation. 1D: z only. */
        flat: boolean;
        /** The middle of what it transforms, before the transform, for “pivot to middle”. */
        center: XZ | null;
        /** Sends the whole new transform; throws with the server's message. */
        commit: (transform: TransformString) => Promise<unknown>;
    } = $props();

    const source = $derived(toSource(transform ?? {}) as TransformString);
    const absent: ExprInfo = { expression: '', value: { kind: 'unevaluated' } };
    const or = (info: ExprInfo | null | undefined) => info ?? absent;
    const identity = $derived(Object.keys(source).length === 0);

    /** Sets one part; an empty value removes it, and its group when that empties. */
    function set(group: 'translate' | 'scale' | 'origin' | 'rotate', axis?: 'x' | 'z') {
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
                if (!empty && group !== 'scale' && flat) {
                    const other = axis === 'x' ? 'z' : 'x';
                    part[other] ??= '0';
                }
                if (Object.keys(part).length) next[group] = part;
                else delete next[group];
            }
            return commit(next as TransformString);
        };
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
        <h3 class="font-semibold">Transform</h3>
        <span class="text-muted text-xs">{identity ? 'none' : ''}</span>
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
    {#if flat}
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
            <ExprInput label="Scale x" info={or(transform?.scale?.x)} commit={set('scale', 'x')} />
            <ExprInput label="Scale z" info={or(transform?.scale?.z)} commit={set('scale', 'z')} />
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
            <ExprInput label="Scale z" info={or(transform?.scale?.z)} commit={set('scale', 'z')} />
            <ExprInput
                label="Pivot z"
                {unit}
                info={or(transform?.origin?.z)}
                commit={set('origin', 'z')} />
        </div>
    {/if}
    <p class="text-muted text-xs">
        Scales{flat ? ' and rotates' : ''} about the pivot, then moves. A negative scale mirrors. Empty
        means none{flat ? '; angles turn counterclockwise' : ''}. Values must be constant.
    </p>
</section>
