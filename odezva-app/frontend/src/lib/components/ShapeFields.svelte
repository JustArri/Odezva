<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import type { ExprInfo, ShapeExprInfo, ShapeString } from '$lib/generated/editor/models';
    import {
        outline,
        outlineBounds,
        isSolid,
        planeShapeLabels,
        shapeIn,
        shapeLabels,
        shapeSource,
        withField,
        formatPoints,
        parsePoints,
        type PlaneShapeType
    } from '$lib/shapes';
    import ExprInput from './ExprInput.svelte';

    let {
        shape,
        unit,
        space = false,
        commit
    }: {
        /** A shape as the server last reported it. */
        shape: ShapeExprInfo;
        /** The project's length unit. */
        unit: string;
        /** 3D, where boxes are solids and keep their type. */
        space?: boolean;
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
    function changeType(type: PlaneShapeType) {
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

    /** The points as text, while they are edited that way. */
    let text = $state<string | null>(null);
    let textError = $state<string | null>(null);
    let copied = $state(false);

    async function applyText() {
        if (source.type !== 'polygon' || text == null) return;
        try {
            await commit({ ...source, points: parsePoints(text) });
            text = null;
            textError = null;
        } catch (failure) {
            textError = failure instanceof Error ? failure.message : String(failure);
        }
    }

    async function copyPoints() {
        if (source.type !== 'polygon') return;
        await navigator.clipboard.writeText(formatPoints(source.points));
        copied = true;
        setTimeout(() => (copied = false), 1500);
    }

    function removePoint(index: number) {
        if (source.type !== 'polygon') return;
        return commit({ ...source, points: source.points.filter((_, i) => i !== index) });
    }
</script>

<div class="grid gap-3">
    {#if space || isSolid(shape.type)}
        <div class="flex w-48 flex-col gap-1">
            <span class="label">Shape</span>
            <span>{space && shape.type === 'box' ? 'Box' : shapeLabels[shape.type]}</span>
        </div>
    {:else}
        <label class="flex w-48 flex-col gap-1">
            <span class="label">Shape</span>
            <select
                class="control"
                value={shape.type}
                onchange={(event) => changeType(event.currentTarget.value as PlaneShapeType)}>
                {#each Object.entries(planeShapeLabels) as [type, label] (type)}
                    <option value={type}>{label}</option>
                {/each}
            </select>
        </label>
    {/if}

    {#if shape.type === 'box'}
        <div class="grid grid-cols-2 gap-3">
            <ExprInput label="x min" {unit} info={shape.min.x!} commit={set('min.x')} />
            <ExprInput label="x max" {unit} info={shape.max.x!} commit={set('max.x')} />
            {#if shape.min.y && shape.max.y}
                <ExprInput label="y min" {unit} info={shape.min.y} commit={set('min.y')} />
                <ExprInput label="y max" {unit} info={shape.max.y} commit={set('max.y')} />
            {/if}
            <ExprInput label="z min" {unit} info={shape.min.z!} commit={set('min.z')} />
            <ExprInput label="z max" {unit} info={shape.max.z!} commit={set('max.z')} />
        </div>
    {:else if shape.type === 'polygon'}
        {#if text != null}
            <div class="grid gap-2">
                <label class="flex flex-col gap-1">
                    <span class="label">Points ({unit}), one per line: x, z</span>
                    <textarea
                        class="control h-48 resize-y py-1 font-mono text-[13px]"
                        spellcheck="false"
                        bind:value={text}
                        onkeydown={(event) => {
                            if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
                                event.preventDefault();
                                applyText();
                            } else if (event.key === 'Escape') {
                                text = null;
                                textError = null;
                            }
                        }}>
                    </textarea>
                </label>
                {#if textError}
                    <p class="text-danger text-xs">{textError}</p>
                {/if}
                <p class="text-muted text-xs">
                    Separate x and z by a comma, a tab (as spreadsheets copy columns), a semicolon
                    or spaces; values may be expressions. A JSON array of [x, z] pairs works too.
                    Lines starting with # are skipped.
                </p>
                <div class="flex gap-2">
                    <button type="button" class="btn btn-primary" onclick={applyText}>Apply</button>
                    <button
                        type="button"
                        class="btn btn-ghost"
                        onclick={() => {
                            text = null;
                            textError = null;
                        }}>
                        Cancel
                    </button>
                </div>
            </div>
        {:else}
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
                <div class="mt-1 flex gap-1">
                    <button type="button" class="btn btn-ghost" onclick={addPoint}>
                        <Icon icon={plus} /> Add point
                    </button>
                    <button
                        type="button"
                        class="btn btn-ghost"
                        title="Edit or paste all points as text"
                        onclick={() => {
                            if (source.type === 'polygon') text = formatPoints(source.points);
                        }}>
                        Edit as text
                    </button>
                    <button
                        type="button"
                        class="btn btn-ghost"
                        title="Copy the points as text, one x, z per line"
                        onclick={copyPoints}>
                        {copied ? 'Copied' : 'Copy points'}
                    </button>
                </div>
            </div>
        {/if}
    {:else if shape.type === 'circle' || shape.type === 'ellipse' || shape.type === 'ring'}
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
    {:else if shape.type === 'sphere' || shape.type === 'ellipsoid'}
        <div class="grid grid-cols-3 gap-3">
            {#each ['x', 'y', 'z'] as const as axis (axis)}
                <ExprInput
                    label="Center {axis}"
                    {unit}
                    info={or(shape.center[axis])}
                    commit={set(`center.${axis}`)} />
            {/each}
            {#if shape.type === 'sphere'}
                <ExprInput label="Radius" {unit} info={shape.radius} commit={set('radius')} />
            {:else}
                {#each ['x', 'y', 'z'] as const as axis (axis)}
                    <ExprInput
                        label="Radius along {axis}"
                        {unit}
                        info={shape.radii[axis]}
                        commit={set(`radii.${axis}`)} />
                {/each}
            {/if}
        </div>
    {:else if shape.type === 'cylinder'}
        <div class="grid grid-cols-3 gap-3">
            {#each ['start', 'end'] as const as end (end)}
                {#each ['x', 'y', 'z'] as const as axis (axis)}
                    <ExprInput
                        label="{end === 'start' ? 'Start' : 'End'} {axis}"
                        {unit}
                        info={or(shape[end][axis])}
                        commit={set(`${end}.${axis}`)} />
                {/each}
            {/each}
            <ExprInput label="Radius" {unit} info={shape.radius} commit={set('radius')} />
            <ExprInput
                label="Inner radius"
                {unit}
                info={or(shape.inner_radius)}
                commit={set('inner_radius')} />
        </div>
    {:else if shape.type === 'extrusion'}
        <div class="grid grid-cols-3 gap-3">
            <div class="flex flex-col gap-1">
                <span class="label">Along</span>
                <span>{shape.axis}</span>
            </div>
            <ExprInput label="From" {unit} info={shape.from} commit={set('from')} />
            <ExprInput label="To" {unit} info={shape.to} commit={set('to')} />
        </div>
    {/if}

    <p class="text-muted text-xs">
        {#if shape.type === 'ring'}
            Leave both angles empty for a whole ring; the arc runs counterclockwise from the start
            angle to the end angle. An inner radius of 0 makes a disk or a pie slice.
        {:else if shape.type === 'polygon'}
            Points in order around the polygon; the last joins the first. Edges must not cross.
        {:else if shape.type === 'cylinder'}
            Leave the inner radius empty for a solid cylinder.
        {:else if shape.type === 'extrusion'}
            Its profile is set through the API for now.
        {/if}
        {#if !space && !isSolid(shape.type)}
            Angles in degrees from +x towards +z, counterclockwise in the view.
        {/if}
        To turn, scale or move the shape, use its transform.
    </p>
</div>
