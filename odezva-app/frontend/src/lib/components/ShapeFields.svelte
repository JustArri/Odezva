<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import type { ExprInfo, ShapeExprInfo, ShapeString } from '$lib/generated/editor/models';
    import {
        outline,
        outlineBounds,
        shapeIn,
        shapeLabels,
        shapeSource,
        withField,
        type ShapeType
    } from '$lib/shapes';
    import ExprInput from './ExprInput.svelte';

    let {
        shape,
        unit,
        commit
    }: {
        /** A 2D shape as the server last reported it. */
        shape: ShapeExprInfo;
        /** The project's length unit. */
        unit: string;
        /** Sends the whole new shape; throws with the server's message. */
        commit: (shape: ShapeString) => Promise<unknown>;
    } = $props();

    const source = $derived(shapeSource(shape));
    const set = (path: string) => (expression: string) =>
        commit(withField(source, path, expression));

    /** An optional field left out: empty, with nothing to show. */
    const absent: ExprInfo = { expression: '', value: { kind: 'unevaluated' } };
    const or = (info: ExprInfo | undefined) => info ?? absent;

    /** Another type keeps the place and size of the current shape. */
    function changeType(type: ShapeType) {
        const form = outline(shape);
        const bounds = form ? outlineBounds(form) : { x: [0, 10], z: [0, 10] };
        return commit(shapeIn(type, bounds.x as [number, number], bounds.z as [number, number]));
    }

    function addPoint() {
        if (source.type !== 'polygon') return;
        // Halfway along the closing edge, which the new point splits.
        const points = shape.type === 'polygon' ? shape.points : [];
        const [first, last] = [points[0], points[points.length - 1]];
        const mid = (a: ExprInfo | undefined, b: ExprInfo | undefined) => {
            const [u, v] = [a?.value, b?.value];
            return u?.kind === 'value' && v?.kind === 'value'
                ? String(Number(((u.value + v.value) / 2).toPrecision(6)))
                : '0';
        };
        return commit({
            ...source,
            points: [...source.points, { x: mid(first.x, last.x), z: mid(first.z, last.z) }]
        });
    }

    function removePoint(index: number) {
        if (source.type !== 'polygon') return;
        return commit({ ...source, points: source.points.filter((_, i) => i !== index) });
    }
</script>

<div class="grid gap-3">
    <label class="flex w-48 flex-col gap-1">
        <span class="label">Shape</span>
        <select
            class="control"
            value={shape.type}
            onchange={(event) => changeType(event.currentTarget.value as ShapeType)}>
            {#each Object.entries(shapeLabels) as [type, label] (type)}
                <option value={type}>{label}</option>
            {/each}
        </select>
    </label>

    {#if shape.type === 'box'}
        <div class="grid grid-cols-2 gap-3">
            <ExprInput label="x min" {unit} info={shape.min.x!} commit={set('min.x')} />
            <ExprInput label="x max" {unit} info={shape.max.x!} commit={set('max.x')} />
            <ExprInput label="z min" {unit} info={shape.min.z!} commit={set('min.z')} />
            <ExprInput label="z max" {unit} info={shape.max.z!} commit={set('max.z')} />
        </div>
    {:else if shape.type === 'polygon'}
        <div class="grid gap-1">
            <div class="text-muted grid grid-cols-[2rem_1fr_1fr_2rem] gap-2 text-xs">
                <span>#</span>
                <span>x ({unit})</span>
                <span>z ({unit})</span>
                <span></span>
            </div>
            {#each shape.points as point, index (index)}
                <div class="grid grid-cols-[2rem_1fr_1fr_2rem] items-center gap-2">
                    <span class="text-muted text-xs tabular-nums">{index}</span>
                    <ExprInput {unit} info={point.x!} commit={set(`points[${index}].x`)} />
                    <ExprInput {unit} info={point.z!} commit={set(`points[${index}].z`)} />
                    <button
                        type="button"
                        class="btn btn-ghost text-muted"
                        title="Remove point {index}"
                        aria-label="Remove point {index}"
                        disabled={shape.points.length <= 3}
                        onclick={() => removePoint(index)}>
                        <Icon icon={trash} />
                    </button>
                </div>
            {/each}
            <div>
                <button type="button" class="btn btn-ghost mt-1" onclick={addPoint}>
                    <Icon icon={plus} /> Add point
                </button>
            </div>
        </div>
    {:else}
        <div class="grid grid-cols-2 gap-3">
            <ExprInput label="Center x" {unit} info={shape.center.x!} commit={set('center.x')} />
            <ExprInput label="Center z" {unit} info={shape.center.z!} commit={set('center.z')} />
            {#if shape.type === 'circle'}
                <ExprInput label="Radius" {unit} info={shape.radius} commit={set('radius')} />
            {:else if shape.type === 'ellipse'}
                <ExprInput
                    label="Radius along x"
                    {unit}
                    info={shape.radii.x}
                    commit={set('radii.x')} />
                <ExprInput
                    label="Radius along z"
                    {unit}
                    info={shape.radii.z}
                    commit={set('radii.z')} />
            {:else if shape.type === 'ring'}
                <ExprInput
                    label="Inner radius"
                    {unit}
                    info={shape.inner_radius}
                    commit={set('inner_radius')} />
                <ExprInput
                    label="Outer radius"
                    {unit}
                    info={shape.outer_radius}
                    commit={set('outer_radius')} />
                <ExprInput
                    label="Start angle"
                    unit="°"
                    info={or(shape.start_angle)}
                    commit={set('start_angle')} />
                <ExprInput
                    label="End angle"
                    unit="°"
                    info={or(shape.end_angle)}
                    commit={set('end_angle')} />
            {/if}
        </div>
    {/if}

    {#if shape.type !== 'circle' && shape.type !== 'ring'}
        <div class="grid grid-cols-2 gap-3">
            <ExprInput
                label="Rotation"
                unit="°"
                info={or('rotation' in shape ? shape.rotation : undefined)}
                commit={set('rotation')} />
        </div>
    {/if}

    <p class="text-muted text-xs">
        {#if shape.type === 'ring'}
            Leave both angles empty for a whole ring; the arc runs counterclockwise from the start
            angle to the end angle. An inner radius of 0 makes a disk or a pie slice.
        {:else if shape.type === 'polygon'}
            Points in order around the polygon; the last joins the first. Edges must not cross.
        {/if}
        Angles in degrees from +x towards +z, counterclockwise in the view.
        {#if shape.type !== 'circle' && shape.type !== 'ring'}
            Rotation turns the shape about its {shape.type === 'polygon' ? 'centroid' : 'center'};
            empty means none.
        {/if}
    </p>
</div>
