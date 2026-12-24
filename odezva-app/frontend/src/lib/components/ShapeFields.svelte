<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import ellipsis from '@iconify-icons/lucide/ellipsis';
    import type {
        BevelString,
        ExprInfo,
        ShapeExprInfo,
        ShapeString,
        VertexExprInfo,
        VertexString
    } from '$lib/generated/editor/models';
    import {
        outline,
        outlineBounds,
        isSolid,
        planeShapeLabels,
        shapeIn,
        shapeLabels,
        solidIn,
        solidTypes,
        type SolidType,
        shapeSource,
        withField,
        formatPoints,
        parsePoints,
        type PlaneShapeType
    } from '$lib/shapes';
    import { solid, solidBounds } from '$lib/solids';
    import { entryStarts, linearInU } from '$lib/stretches';
    import ExprInput from './ExprInput.svelte';
    import Help from './Help.svelte';

    let {
        shape,
        unit,
        space = false,
        axes = { x: 'x', z: 'z' },
        sampled = null,
        commit
    }: {
        /** A shape as the server last reported it. */
        shape: ShapeExprInfo;
        /** The shape with its stretches sampled, when it has any. */
        sampled?: ShapeExprInfo | null;
        /** The project's length unit. */
        unit: string;
        /** 3D, where boxes are solids and keep their type. */
        space?: boolean;
        /**
         * The names shown for a plane shape's x and z: a sheet's profile,
         * given in x–z, shows its own plane's axes.
         */
        axes?: { x: string; z: string };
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

    /** Another solid keeps the box of the current one, its axis along z. */
    function changeSolid(type: SolidType) {
        const form = solid(shape);
        const bounds = form ? solidBounds(form) : { min: [0, 0, 0], max: [10, 10, 10] };
        return commit(
            solidIn(
                type,
                bounds.min as [number, number, number],
                bounds.max as [number, number, number]
            )
        );
    }

    const num = (info: ExprInfo | undefined) =>
        info?.value.kind === 'value' ? info.value.value : null;
    const fmt = (v: number) => String(Number(v.toPrecision(6)));

    /** The coordinates of a point list's points: x, y and z for a tube's. */
    const keys = $derived<('x' | 'y' | 'z')[]>(
        shape.type === 'tube' ? ['x', 'y', 'z'] : ['x', 'z']
    );
    const keyLabel = (key: 'x' | 'y' | 'z') => (key === 'x' ? axes.x : key === 'z' ? axes.z : 'y');
    /** Point fields from values in the order of `keys`. */
    const fields = (values: number[] | string[]) =>
        Object.fromEntries(
            keys.map((key, i) => [key, typeof values[i] === 'number' ? fmt(values[i]) : values[i]])
        ) as VertexString;

    /** Whether a tube's points close into a ring, whose first point is a corner. */
    const ring = (infos: VertexExprInfo[]) => {
        const [first, last] = [infos[0], infos[infos.length - 1]];
        return (
            infos.length >= 3 &&
            !first.u &&
            !last.u &&
            keys.every((key) => first[key]?.expression === last[key]?.expression)
        );
    };

    /** A point list of the source: `points`, or `holes.h`. */
    function listAt(copy: ShapeString, path: string): VertexString[] | null {
        if (copy.type !== 'polygon' && copy.type !== 'path' && copy.type !== 'tube') return null;
        if (path === 'points') return copy.points;
        return copy.type === 'polygon' ? (copy.holes?.[Number(path.split('.')[1])] ?? null) : null;
    }

    /** Commits the source with the point list at `path` changed by `change`. */
    function editList(path: string, change: (points: VertexString[]) => VertexString[]) {
        const copy = JSON.parse(JSON.stringify(source)) as ShapeString;
        const points = listAt(copy, path);
        if (!points) return;
        points.splice(0, points.length, ...change(points));
        return commit(copy);
    }

    /** The sampled points of the point list at `path`: `points`, or `holes.h`. */
    function samplesAt(path: string): VertexExprInfo[] | null {
        if (sampled?.type !== 'polygon' && sampled?.type !== 'path' && sampled?.type !== 'tube')
            return null;
        if (path === 'points') return sampled.points;
        return sampled.type === 'polygon'
            ? (sampled.holes?.[Number(path.split('.')[1])] ?? null)
            : null;
    }

    /** Values of the point list at `path`, a stretch's where it starts, `null` where one is missing. */
    const valuesAt = (path: string, infos: VertexExprInfo[]) =>
        valuesOf(entryStarts(infos, samplesAt(path)));

    /** Values of a point list, `null` where one is missing. */
    const valuesOf = (infos: VertexExprInfo[]) =>
        infos.map((v) => {
            const values = keys.map((key) => num(v[key]));
            return values.some((value) => value == null) ? null : (values as number[]);
        });

    function addPoint(path: string, infos: VertexExprInfo[], closed: boolean) {
        const values = valuesAt(path, infos);
        const [last, before, first] = [
            values[values.length - 1],
            values[values.length - 2],
            values[0]
        ];
        // A polygon's new point splits its closing edge; a path goes on as far again.
        let at = keys.map(() => 0);
        if (closed && first && last) at = first.map((v, i) => (v + last[i]) / 2);
        else if (!closed && last && before) at = last.map((v, i) => 2 * v - before[i]);
        return editList(path, (points) => [...points, fields(at)]);
    }

    function removePoint(path: string, index: number) {
        return editList(path, (points) => points.filter((_, i) => i !== index));
    }

    /**
     * Makes point `index` a stretch, a straight run in `$u` from it to the
     * next point to start from, or a plain point again at where it starts.
     */
    function toggleStretch(path: string, infos: VertexExprInfo[], index: number) {
        const values = valuesAt(path, infos);
        const [a, b] = [values[index], values[(index + 1) % values.length]];
        return editList(path, (points) =>
            points.map((point, i) => {
                if (i !== index) return point;
                if (point.u) {
                    const plain = { ...point, u: undefined };
                    return a ? { ...plain, ...fields(a) } : plain;
                }
                if (!a || !b) return point;
                return {
                    ...fields(a.map((v, i) => linearInU(v, b[i]))),
                    u: { segments: 32 }
                };
            })
        );
    }

    function setSegments(path: string, index: number, segments: number) {
        return editList(path, (points) =>
            points.map((point, i) =>
                i === index && point.u ? { ...point, u: { ...point.u, segments } } : point
            )
        );
    }

    /**
     * Makes the edge into point `index` an arc, through a point a quarter of
     * its length off its middle, or straight again.
     */
    function toggleArc(path: string, infos: VertexExprInfo[], index: number) {
        const values = valuesAt(path, infos);
        const [a, b] = [values[(index + values.length - 1) % values.length], values[index]];
        return editList(path, (points) =>
            points.map((point, i) => {
                if (i !== index) return point;
                if (point.through) return { ...point, through: undefined };
                if (!a || !b) return point;
                const d = b.map((v, i) => v - a[i]);
                // Off the middle across the edge: in the plane, or in 3D
                // across it and z (x for an edge along z).
                let off = d.length === 2 ? [d[1], -d[0]] : [d[1], -d[0], 0];
                if (d.length === 3 && Math.hypot(off[0], off[1]) <= 1e-9 * Math.hypot(...d))
                    off = [0, d[2], -d[1]];
                const scale = Math.hypot(...d) / Math.hypot(...off) / 4;
                const through = fields(a.map((v, i) => (v + b[i]) / 2 + off[i] * scale));
                return { ...point, through };
            })
        );
    }

    function addHole() {
        if (source.type !== 'polygon' || shape.type !== 'polygon') return;
        const values = valuesOf(shape.points).filter((p) => p != null);
        if (!values.length) return;
        const xs = values.map((p) => p[0]);
        const zs = values.map((p) => p[1]);
        const [cx, cz] = [
            (Math.min(...xs) + Math.max(...xs)) / 2,
            (Math.min(...zs) + Math.max(...zs)) / 2
        ];
        const h =
            Math.min(Math.max(...xs) - Math.min(...xs), Math.max(...zs) - Math.min(...zs)) / 8;
        const square: VertexString[] = [
            [cx - h, cz - h],
            [cx + h, cz - h],
            [cx + h, cz + h],
            [cx - h, cz + h]
        ].map(([x, z]) => ({ x: fmt(x), z: fmt(z) }));
        return commit({ ...source, holes: [...(source.holes ?? []), square] });
    }

    function removeHole(index: number) {
        if (source.type !== 'polygon') return;
        const holes = (source.holes ?? []).filter((_, i) => i !== index);
        return commit({ ...source, holes: holes.length ? holes : undefined });
    }

    /** The point whose arc and bevel fields are open, as `path.index`. */
    let open = $state<string | null>(null);

    /** The points as text, while they are edited that way. */
    let text = $state<string | null>(null);
    let textError = $state<string | null>(null);
    let copied = $state(false);

    async function applyText() {
        if ((source.type !== 'polygon' && source.type !== 'path') || text == null) return;
        try {
            const old = source.points;
            // A point keeps its arc and bevel where it keeps its place.
            const points = parsePoints(text).map((p, i) => {
                return { ...old[i], ...p };
            });
            await commit({ ...source, points });
            text = null;
            textError = null;
        } catch (failure) {
            textError = failure instanceof Error ? failure.message : String(failure);
        }
    }

    /** Commits the box's bevels changed by `change`; none left drops the list. */
    function editBevels(change: (bevels: BevelString[]) => BevelString[]) {
        if (source.type !== 'box') return Promise.resolve();
        const bevels = change(JSON.parse(JSON.stringify(source.bevels ?? [])));
        return commit({ ...source, bevels: bevels.length ? bevels : undefined });
    }

    function addBevel() {
        let size = 1;
        if (shape.type === 'box') {
            const sides = (['x', 'y', 'z'] as const).flatMap((a) => {
                const [lo, hi] = [num(shape.min[a]), num(shape.max[a])];
                return lo == null || hi == null ? [] : [Math.abs(hi - lo)];
            });
            if (sides.length) size = Math.min(...sides) / 10;
        }
        return editBevels((bevels) => [...bevels, { edges: ['all'], fillet: fmt(size) }]);
    }

    /** Commits bevel `index` changed by `change`. */
    const editBevel = (index: number, change: (bevel: BevelString) => BevelString) =>
        editBevels((bevels) => bevels.map((bevel, i) => (i === index ? change(bevel) : bevel)));

    const setBevelEdges = (index: number, edges: string) =>
        editBevel(index, (bevel) => ({
            ...bevel,
            edges: edges
                .split(',')
                .map((edge) => edge.trim())
                .filter(Boolean)
        }));

    const setBevelKind = (index: number, kind: 'fillet' | 'chamfer') =>
        editBevel(index, (bevel) => ({
            edges: bevel.edges,
            [kind]: bevel.fillet ?? bevel.chamfer ?? '1'
        }));

    const setBevelSize = (index: number, size: string) =>
        editBevel(index, (bevel) => ({
            edges: bevel.edges,
            [bevel.fillet != null ? 'fillet' : 'chamfer']: size
        }));

    async function copyPoints() {
        if (source.type !== 'polygon' && source.type !== 'path') return;
        await navigator.clipboard.writeText(formatPoints(source.points));
        copied = true;
        setTimeout(() => (copied = false), 1500);
    }
</script>

{#snippet shapeHelp()}
    {#if shape.type === 'ring'}
        <p>
            Leave both angles empty for a whole ring; the arc runs counterclockwise from the start
            angle to the end angle.
        </p>
        <p>An inner radius of 0 makes a disk or a pie slice.</p>
    {:else if shape.type === 'polygon'}
        <p>Points in order around the polygon; the last joins the first.</p>
        <ul>
            <li>Edges must not cross, and holes lie inside apart from each other.</li>
            <li>
                Under <Icon icon={ellipsis} class="inline" />, an arc point makes the edge into a
                point an arc through it, and a fillet or chamfer rounds or cuts the corner between
                two straight edges.
            </li>
        </ul>
    {:else if shape.type === 'path'}
        <p>
            A trace of the width along its points; an arc point makes the stretch into a point an
            arc through it. Bends are round.
        </p>
    {:else if shape.type === 'cylinder' || shape.type === 'cone'}
        <p>For a pipe, wrap it in a shell open at its start and end.</p>
    {:else if shape.type === 'tube'}
        <p>
            Every point within the radius of the line through its points, as a thick wire, a rod or
            a pipe. A line whose last point is its first is a ring.
        </p>
        <ul>
            <li>
                Under <Icon icon={ellipsis} class="inline" />, an arc point makes the edge into a
                point an arc through it, a bend radius rounds the line's corner, and a stretch makes
                a helix one point.
            </li>
            <li>Corners without a bend radius are round on the outside.</li>
            <li>An offset or a shell of a tube changes its radius.</li>
        </ul>
    {:else if shape.type === 'torus'}
        <p>The radius runs from the center to the middle of the tube, around the axis.</p>
    {/if}
    {#if !space && !isSolid(shape.type)}
        <p>
            Angles in degrees from +{axes.x} towards +{axes.z}{axes.x === 'x' && axes.z === 'z'
                ? ', counterclockwise in the view'
                : ''}.
        </p>
    {/if}
    <p>To turn, scale or move the shape, use its transform.</p>
{/snippet}

{#snippet pointList(infos: VertexExprInfo[], path: string, closed: boolean)}
    {@const columns =
        keys.length === 3
            ? 'grid grid-cols-[2rem_1fr_1fr_1fr_2rem_2rem] gap-2'
            : 'grid grid-cols-[2rem_1fr_1fr_2rem_2rem] gap-2'}
    {@const bends = shape.type === 'tube'}
    <div class={['text-muted text-xs', columns]}>
        <span>#</span>
        {#each keys as key (key)}
            <span>{keyLabel(key)} ({unit})</span>
        {/each}
        <span></span>
        <span></span>
    </div>
    {#each infos as point, index (index)}
        {@const key = `${path}.${index}`}
        {@const at = `${path === 'points' ? 'points' : path.replace(/\.(\d+)$/, '[$1]')}[${index}]`}
        <div class={['items-center', columns]}>
            <span
                class="text-muted text-xs tabular-nums"
                title={point.u
                    ? `Point ${index} is a stretch: its coordinates are formulas in $u`
                    : undefined}>
                {index}{point.u ? ' ∿' : ''}
            </span>
            {#each keys as key (key)}
                <ExprInput {unit} info={point[key]!} commit={set(`${at}.${key}`)} />
            {/each}
            <button
                type="button"
                class={[
                    'btn btn-ghost',
                    point.through || point.fillet || point.chamfer || point.u ? '' : 'text-muted'
                ]}
                title="{bends ? 'Arc, bend' : 'Arc, corner'} or stretch of point {index}"
                aria-label="{bends ? 'Arc, bend' : 'Arc, corner'} or stretch of point {index}"
                aria-expanded={open === key}
                onclick={() => (open = open === key ? null : key)}>
                <Icon icon={ellipsis} />
            </button>
            <button
                type="button"
                class="btn btn-ghost text-muted"
                title="Remove point {index}"
                aria-label="Remove point {index}"
                disabled={infos.length <= (closed ? 3 : 2)}
                onclick={() => removePoint(path, index)}>
                <Icon icon={trash} />
            </button>
        </div>
        {#if open === key}
            <div class="ml-8 grid grid-cols-2 gap-2 border-l pl-3">
                <label
                    class="col-span-2 flex items-center gap-2 text-xs"
                    title="A stretch stands for the points at $u along its range, its coordinates formulas in $u">
                    <input
                        type="checkbox"
                        checked={!!point.u}
                        onchange={() => toggleStretch(path, infos, index)} />
                    Stretch in $u
                </label>
                {#if point.u}
                    <ExprInput
                        label="$u from"
                        info={or(point.u.from)}
                        commit={set(`${at}.u.from`)} />
                    <ExprInput label="$u to" info={or(point.u.to)} commit={set(`${at}.u.to`)} />
                    <label class="col-span-2 flex items-center gap-2 text-xs">
                        Segments
                        <input
                            type="number"
                            class="input w-24"
                            min="1"
                            max="4096"
                            value={point.u.segments ?? 32}
                            onchange={(event) => {
                                const n = Number(event.currentTarget.value);
                                if (Number.isInteger(n) && n >= 1 && n <= 4096)
                                    setSegments(path, index, n);
                            }} />
                    </label>
                {/if}
                {#if !point.u && (closed || index > 0)}
                    <label class="col-span-2 flex items-center gap-2 text-xs">
                        <input
                            type="checkbox"
                            checked={!!point.through}
                            onchange={() => toggleArc(path, infos, index)} />
                        Arc from point {closed
                            ? (index + infos.length - 1) % infos.length
                            : index - 1}
                    </label>
                {/if}
                {#if point.through && !point.u}
                    {#each keys as key (key)}
                        <ExprInput
                            label="Through {keyLabel(key)}"
                            {unit}
                            info={point.through[key]!}
                            commit={set(`${at}.through.${key}`)} />
                    {/each}
                {/if}
                {#if bends && !point.u && (index > 0 ? index < infos.length - 1 : ring(infos))}
                    <ExprInput
                        label="Bend radius"
                        {unit}
                        info={or(point.fillet)}
                        commit={set(`${at}.fillet`)} />
                {/if}
                {#if closed && !point.u}
                    <ExprInput
                        label="Fillet radius"
                        {unit}
                        info={or(point.fillet)}
                        commit={set(`${at}.fillet`)} />
                    <ExprInput
                        label="Chamfer"
                        {unit}
                        info={or(point.chamfer)}
                        commit={set(`${at}.chamfer`)} />
                {/if}
            </div>
        {/if}
    {/each}
    <div class="mt-1">
        <button type="button" class="btn btn-ghost" onclick={() => addPoint(path, infos, closed)}>
            <Icon icon={plus} /> Add point
        </button>
    </div>
{/snippet}

<div class="grid gap-3">
    {#if space}
        <label class="flex w-48 flex-col gap-1">
            <span class="label flex items-center gap-1">
                Shape
                <Help title={space && shape.type === 'box' ? 'Box' : shapeLabels[shape.type]}>
                    {@render shapeHelp()}
                </Help>
            </span>
            <select
                class="control"
                value={shape.type}
                title="Another shape keeps this one's box, its axis along z"
                onchange={(event) => changeSolid(event.currentTarget.value as SolidType)}>
                {#each solidTypes as type (type)}
                    <option value={type}>{type === 'box' ? 'Box' : shapeLabels[type]}</option>
                {/each}
                {#if !(solidTypes as readonly string[]).includes(shape.type)}
                    <option value={shape.type} disabled>{shapeLabels[shape.type]}</option>
                {/if}
            </select>
        </label>
    {:else if isSolid(shape.type)}
        <div class="flex w-48 flex-col gap-1">
            <span class="label flex items-center gap-1">
                Shape
                <Help title={space && shape.type === 'box' ? 'Box' : shapeLabels[shape.type]}>
                    {@render shapeHelp()}
                </Help>
            </span>
            <span>{shapeLabels[shape.type]}</span>
        </div>
    {:else}
        <label class="flex w-48 flex-col gap-1">
            <span class="label flex items-center gap-1">
                Shape
                <Help title={space && shape.type === 'box' ? 'Box' : shapeLabels[shape.type]}>
                    {@render shapeHelp()}
                </Help>
            </span>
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
            <ExprInput label="{axes.x} min" {unit} info={shape.min.x!} commit={set('min.x')} />
            <ExprInput label="{axes.x} max" {unit} info={shape.max.x!} commit={set('max.x')} />
            {#if shape.min.y && shape.max.y}
                <ExprInput label="y min" {unit} info={shape.min.y} commit={set('min.y')} />
                <ExprInput label="y max" {unit} info={shape.max.y} commit={set('max.y')} />
            {/if}
            <ExprInput label="{axes.z} min" {unit} info={shape.min.z!} commit={set('min.z')} />
            <ExprInput label="{axes.z} max" {unit} info={shape.max.z!} commit={set('max.z')} />
        </div>
        <div class="grid gap-1">
            <span class="label flex items-center gap-1">
                {space ? 'Edge bevels' : 'Corner bevels'}
                <Help title={space ? 'Edge bevels' : 'Corner bevels'}>
                    {#if space}
                        <!-- prettier-ignore -->
                        <p>
                            A bevel's edges are names like <code>x_max·z_max</code>, a face like
                            <code>y_min</code>
                            for all its edges, or
                            <code>all</code>; separate several by commas.
                        </p>
                        <p>Three equal fillets round their corner into a ball.</p>
                    {:else}
                        <!-- prettier-ignore -->
                        <p>
                            A bevel's corners are names like
                            <code>{axes.x}_max·{axes.z}_max</code>, a side like
                            <code>{axes.x}_min</code>
                            for both its corners, or
                            <code>all</code>; separate several by commas.
                        </p>
                    {/if}
                </Help>
            </span>
            {#each shape.bevels ?? [] as bevel, index (index)}
                <div class="grid grid-cols-[7rem_1fr_2rem] items-end gap-2">
                    <label class="col-span-3 flex flex-col gap-1">
                        <span class="text-muted text-xs">{space ? 'Edges' : 'Corners'}</span>
                        <input
                            class="control"
                            value={bevel.edges.join(', ')}
                            onchange={(event) => setBevelEdges(index, event.currentTarget.value)} />
                    </label>
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Kind</span>
                        <select
                            class="control"
                            value={bevel.fillet ? 'fillet' : 'chamfer'}
                            onchange={(event) =>
                                setBevelKind(
                                    index,
                                    event.currentTarget.value as 'fillet' | 'chamfer'
                                )}>
                            <option value="fillet">Fillet</option>
                            <option value="chamfer">Chamfer</option>
                        </select>
                    </label>
                    <ExprInput
                        label={bevel.fillet ? 'Radius' : 'Size'}
                        {unit}
                        info={(bevel.fillet ?? bevel.chamfer)!}
                        commit={(expression) => setBevelSize(index, expression)} />
                    <button
                        type="button"
                        class="btn btn-ghost text-muted"
                        title="Remove bevel {index}"
                        aria-label="Remove bevel {index}"
                        onclick={() =>
                            editBevels((bevels) => bevels.filter((_, i) => i !== index))}>
                        <Icon icon={trash} />
                    </button>
                </div>
            {/each}
            <div>
                <button type="button" class="btn btn-ghost" onclick={addBevel}>
                    <Icon icon={plus} /> Add bevel
                </button>
            </div>
        </div>
    {:else if shape.type === 'tube'}
        <div class="grid grid-cols-2 gap-3">
            <ExprInput label="Radius" {unit} info={shape.radius} commit={set('radius')} />
            <label class="flex flex-col gap-1">
                <span class="label">Ends</span>
                <select
                    class="control"
                    value={shape.ends ?? 'round'}
                    onchange={(event) => {
                        if (source.type !== 'tube') return;
                        const ends = event.currentTarget.value as 'round' | 'flat';
                        return commit({ ...source, ends: ends === 'round' ? undefined : ends });
                    }}>
                    <option value="round">Round</option>
                    <option value="flat">Flat</option>
                </select>
            </label>
        </div>
        <div class="grid gap-1">
            {@render pointList(shape.points, 'points', false)}
        </div>
    {:else if shape.type === 'polygon' || shape.type === 'path'}
        {#if shape.type === 'path'}
            <div class="grid grid-cols-2 gap-3">
                <ExprInput label="Width" {unit} info={shape.width} commit={set('width')} />
                <label class="flex flex-col gap-1">
                    <span class="label">Ends</span>
                    <select
                        class="control"
                        value={shape.ends ?? 'round'}
                        onchange={(event) => {
                            if (source.type !== 'path') return;
                            const ends = event.currentTarget.value as 'round' | 'flat';
                            return commit({ ...source, ends: ends === 'round' ? undefined : ends });
                        }}>
                        <option value="round">Round</option>
                        <option value="flat">Flat</option>
                    </select>
                </label>
            </div>
        {/if}
        {#if text != null}
            <div class="grid gap-2">
                <label class="flex flex-col gap-1">
                    <span class="label flex items-center gap-1">
                        Points ({unit}), one per line: {axes.x}, {axes.z}
                        <Help title="Points">
                            <p>
                                Separate {axes.x} and {axes.z} by a comma, a tab (as spreadsheets copy
                                columns), a semicolon or spaces; values may be expressions.
                            </p>
                            <p>A JSON array of [{axes.x}, {axes.z}] pairs works too.</p>
                            <p>Lines starting with # are skipped.</p>
                        </Help>
                    </span>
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
                {@render pointList(shape.points, 'points', shape.type === 'polygon')}
                <div class="mt-1 flex flex-wrap gap-1">
                    <button
                        type="button"
                        class="btn btn-ghost"
                        title="Edit or paste all points as text"
                        onclick={() => {
                            if (source.type === 'polygon' || source.type === 'path')
                                text = formatPoints(source.points);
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
                    {#if shape.type === 'polygon'}
                        <button type="button" class="btn btn-ghost" onclick={addHole}>
                            <Icon icon={plus} /> Add hole
                        </button>
                    {/if}
                </div>
            </div>
            {#if shape.type === 'polygon'}
                {#each shape.holes ?? [] as hole, h (h)}
                    <div class="grid gap-1">
                        <div class="flex items-center justify-between">
                            <span class="label">Hole {h}</span>
                            <button
                                type="button"
                                class="btn btn-ghost text-muted"
                                title="Remove hole {h}"
                                aria-label="Remove hole {h}"
                                onclick={() => removeHole(h)}>
                                <Icon icon={trash} />
                            </button>
                        </div>
                        {@render pointList(hole, `holes.${h}`, true)}
                    </div>
                {/each}
            {/if}
        {/if}
    {:else if shape.type === 'circle' || shape.type === 'ellipse' || shape.type === 'ring'}
        <div class="grid grid-cols-2 gap-3">
            <ExprInput
                label="Center {axes.x}"
                {unit}
                info={shape.center.x!}
                commit={set('center.x')} />
            <ExprInput
                label="Center {axes.z}"
                {unit}
                info={shape.center.z!}
                commit={set('center.z')} />
            {#if shape.type === 'circle'}
                <ExprInput label="Radius" {unit} info={shape.radius} commit={set('radius')} />
            {:else if shape.type === 'ellipse'}
                <ExprInput
                    label="Radius along {axes.x}"
                    {unit}
                    info={shape.radii.x}
                    commit={set('radii.x')} />
                <ExprInput
                    label="Radius along {axes.z}"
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
        </div>
    {:else if shape.type === 'cone'}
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
            <ExprInput label="Start radius" {unit} info={shape.radius} commit={set('radius')} />
            <ExprInput
                label="End radius"
                {unit}
                info={shape.end_radius}
                commit={set('end_radius')} />
        </div>
    {:else if shape.type === 'torus'}
        <div class="grid grid-cols-3 gap-3">
            {#each ['x', 'y', 'z'] as const as axis (axis)}
                <ExprInput
                    label="Center {axis}"
                    {unit}
                    info={or(shape.center[axis])}
                    commit={set(`center.${axis}`)} />
            {/each}
            <label class="flex flex-col gap-1">
                <span class="label">Axis</span>
                <select
                    class="control"
                    value={shape.axis}
                    onchange={(event) => {
                        if (source.type !== 'torus') return;
                        const axis = event.currentTarget.value as 'x' | 'y' | 'z';
                        return commit({ ...source, axis });
                    }}>
                    {#each ['x', 'y', 'z'] as axis (axis)}
                        <option value={axis}>{axis}</option>
                    {/each}
                </select>
            </label>
            <ExprInput label="Radius" {unit} info={shape.radius} commit={set('radius')} />
            <ExprInput
                label="Tube radius"
                {unit}
                info={shape.tube_radius}
                commit={set('tube_radius')} />
        </div>
    {/if}
</div>
