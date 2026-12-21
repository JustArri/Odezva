<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import type {
        Axis,
        CellsString,
        CornerKind,
        Dimension,
        ExprInfo,
        LatticeStepString,
        NodePatch,
        PointExprInfo,
        PointGroup,
        PointString
    } from '$lib/generated/editor/models';
    import type { CopyInfo } from '$lib/nodes';
    import { copyMaps, groupLabels } from '$lib/copies';
    import ExprInput from './ExprInput.svelte';
    import MaskCard from './MaskCard.svelte';
    import MaskGrid from './MaskGrid.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';

    let {
        node,
        unit,
        dimension,
        masks = [],
        store,
        commit
    }: {
        /** A copy node as the server last reported it. */
        node: CopyInfo;
        /** The project's length unit. */
        unit: string;
        dimension: Dimension;
        /** The project's masks' names, which an array may read. */
        masks?: string[];
        /** The project, to show and edit the array's mask in place. */
        store?: ProjectStore;
        /** Sends the changed fields; throws with the server's message. */
        commit: (patch: NodePatch) => Promise<unknown>;
    } = $props();

    const axes = $derived<Axis[]>(
        dimension === 'one' ? ['z'] : dimension === 'two' ? ['x', 'z'] : ['x', 'y', 'z']
    );
    const copies = $derived(copyMaps(node)?.length ?? null);

    /** A point's sources, absent axes left out. */
    const source = (point: PointExprInfo | null | undefined): PointString => {
        const out: PointString = {};
        for (const axis of ['x', 'y', 'z'] as const) {
            const field = point?.[axis];
            if (field) out[axis] = field.expression;
        }
        return out;
    };

    const steps = (): LatticeStepString[] =>
        node.kind === 'array'
            ? node.steps.map((step) => ({ count: step.count.expression, step: source(step.step) }))
            : [];

    const setStep = (k: number, change: (step: LatticeStepString) => LatticeStepString) =>
        commit({ steps: steps().map((step, i) => (i === k ? change(step) : step)) });

    /** A free direction for a new step: the first axis no step runs along. */
    function addStep() {
        const used = new Set(steps().flatMap((step) => Object.keys(step.step)));
        const axis = axes.find((a) => !used.has(a)) ?? axes[0];
        return commit({ steps: [...steps(), { count: '2', step: { [axis]: '10' } }] });
    }

    const origin = (): PointExprInfo | null | undefined =>
        node.kind === 'array' ? null : node.origin;

    const setOrigin = (axis: Axis, expression: string) =>
        commit({ origin: { ...source(origin()), [axis]: expression } });

    /** The array's cells as sources, or `null` when every copy is there. */
    const cells = (): CellsString | null => {
        if (node.kind !== 'array' || !node.cells) return null;
        const c = node.cells;
        return {
            ...(c.mask ? { mask: c.mask } : { states: c.states?.expression ?? '1' }),
            absent: c.absent ?? true,
            corners: c.corners ? { kind: c.corners.kind, width: c.corners.width.expression } : null
        };
    };
    const cellsMode = $derived(
        node.kind !== 'array' || !node.cells ? 'all' : node.cells.mask ? 'mask' : 'states'
    );

    function setMode(mode: string) {
        if (mode === 'all') return commit({ cells: null });
        const base = cells() ?? { absent: true, corners: null };
        const rest = { absent: base.absent, corners: base.corners };
        return commit({
            cells:
                mode === 'states'
                    ? { ...rest, states: '1' }
                    : { ...rest, mask: masks.includes(mode) ? mode : (masks[0] ?? '') }
        });
    }

    const setCells = (change: Partial<CellsString>) =>
        commit({ cells: { ...(cells() ?? {}), ...change } });

    function setCorners(kind: string) {
        const now = cells()?.corners;
        return setCells({
            corners:
                kind === 'as-drawn'
                    ? null
                    : { kind: kind as CornerKind, width: now?.width ?? '0.1' }
        });
    }

    const shownMask = $derived(
        node.kind === 'array' && node.cells?.mask
            ? store?.details?.masks.find((mask) => mask.name === node.cells?.mask)
            : undefined
    );

    /** The states a state expression gives, as a grid, or `null` before it has them. */
    const expressionStates = $derived.by(() => {
        if (node.kind !== 'array' || !node.cells?.states) return null;
        const cells = store?.details?.cell_states?.find((array) => array.id === node.id);
        if (!cells?.copies.length) return null;
        const size = [0, 1, 2].map((d) =>
            Math.max(0, ...cells.copies.map((copy) => (copy.index[d] ?? 0) + 1))
        );
        const states = Array<number>(size[0] * size[1] * size[2]).fill(0);
        for (const copy of cells.copies) {
            const [i = 0, j = 0, k = 0] = copy.index;
            states[i + size[0] * (j + size[1] * k)] = copy.state;
        }
        const levels = Math.max(2, ...states.map((state) => state + 1));
        return { size: size.slice(0, node.steps.length), states, levels };
    });

    const zero: ExprInfo = { expression: '0', value: { kind: 'value', value: 0 } };
    const or = (info: ExprInfo | undefined | null) => info ?? zero;
</script>

<div class="grid gap-3">
    {#if node.kind === 'array'}
        <span class="label">Steps</span>
        {#each node.steps as step, k (k)}
            <div
                class="grid items-end gap-2"
                style:grid-template-columns="5rem repeat({axes.length}, minmax(0, 1fr)) 2rem">
                <ExprInput
                    label="Count"
                    info={step.count}
                    commit={(count) => setStep(k, (s) => ({ ...s, count }))} />
                {#each axes as axis (axis)}
                    <ExprInput
                        label="Step {axis}"
                        {unit}
                        info={or(step.step[axis])}
                        commit={(value) =>
                            setStep(k, (s) => ({ ...s, step: { ...s.step, [axis]: value } }))} />
                {/each}
                <button
                    type="button"
                    class="btn btn-ghost text-muted"
                    title="Remove step {k}"
                    aria-label="Remove step {k}"
                    disabled={node.steps.length <= 1}
                    onclick={() => commit({ steps: steps().filter((_, i) => i !== k) })}>
                    <Icon icon={trash} />
                </button>
            </div>
        {/each}
        {#if node.steps.length < axes.length}
            <div>
                <button type="button" class="btn btn-ghost" onclick={addStep}>
                    <Icon icon={plus} /> Add a direction
                </button>
            </div>
        {/if}
        <span class="label">Cells</span>
        <div class="flex flex-wrap items-end gap-3">
            <select
                class="control"
                aria-label="Which copies are there"
                value={cellsMode === 'mask' ? (node.cells?.mask ?? '') : cellsMode}
                onchange={(event) => setMode(event.currentTarget.value)}>
                <option value="all">Every copy</option>
                {#each masks as mask (mask)}
                    <option value={mask}>Mask {mask}</option>
                {/each}
                <option value="states">States from an expression</option>
            </select>
            {#if cellsMode !== 'all'}
                <label class="flex items-center gap-2">
                    <input
                        type="checkbox"
                        checked={node.cells?.absent ?? true}
                        onchange={(event) => setCells({ absent: event.currentTarget.checked })} />
                    <span>State 0 left out</span>
                </label>
            {/if}
        </div>
        {#if cellsMode === 'mask' && shownMask && store}
            <MaskCard {store} mask={shownMask} compact />
        {/if}
        {#if cellsMode === 'states' && node.cells?.states}
            <ExprInput
                label="State"
                info={node.cells.states}
                commit={(states) => setCells({ states })} />
            {#if expressionStates}
                <MaskGrid
                    size={expressionStates.size}
                    states={expressionStates.states}
                    levels={expressionStates.levels}
                    cell={Math.max(
                        4,
                        Math.min(16, Math.floor(240 / Math.max(...expressionStates.size)))
                    )} />
            {/if}
        {/if}
        {#if cellsMode !== 'all'}
            <div class="flex flex-wrap items-end gap-3">
                <label class="flex flex-col gap-1">
                    <span class="label">Diagonal corners</span>
                    <select
                        class="control"
                        value={node.cells?.corners?.kind ?? 'as-drawn'}
                        onchange={(event) => setCorners(event.currentTarget.value)}>
                        <option value="as-drawn">As drawn</option>
                        <option value="join">Joined</option>
                        <option value="separate">Separated</option>
                    </select>
                </label>
                {#if node.cells?.corners}
                    <div class="w-32">
                        <ExprInput
                            label={node.cells.corners.kind === 'join' ? 'Bridge width' : 'Gap'}
                            {unit}
                            info={node.cells.corners.width}
                            commit={(width) =>
                                setCells({
                                    corners: { kind: node.cells?.corners?.kind ?? 'join', width }
                                })} />
                    </div>
                {/if}
            </div>
        {/if}
    {:else}
        <div class="flex flex-wrap items-end gap-3">
            {#if node.kind === 'symmetric'}
                <label class="flex flex-col gap-1">
                    <span class="label">Group</span>
                    <select
                        class="control"
                        value={node.group}
                        onchange={(event) =>
                            commit({ group: event.currentTarget.value as PointGroup })}>
                        {#each Object.entries(groupLabels) as [group, label] (group)}
                            <option value={group}>{label}</option>
                        {/each}
                    </select>
                </label>
            {/if}
            {#if node.kind === 'mirror' || dimension === 'three'}
                <label class="flex flex-col gap-1">
                    <span class="label">{node.kind === 'mirror' ? 'Across' : 'About'}</span>
                    <select
                        class="control"
                        value={node.axis ?? 'y'}
                        onchange={(event) => commit({ axis: event.currentTarget.value as Axis })}>
                        {#each axes as axis (axis)}
                            <option value={axis}>{axis}</option>
                        {/each}
                    </select>
                </label>
            {/if}
            {#if node.kind === 'polar'}
                <div class="w-28">
                    <ExprInput
                        label="Count"
                        info={node.count}
                        commit={(count) => commit({ count })} />
                </div>
            {/if}
        </div>
        <div class="grid gap-3" style:grid-template-columns="repeat({axes.length}, minmax(0, 1fr))">
            {#each axes as axis (axis)}
                <ExprInput
                    label="Origin {axis}"
                    {unit}
                    info={or(origin()?.[axis])}
                    commit={(value) => setOrigin(axis, value)} />
            {/each}
        </div>
    {/if}
    <label class="flex items-center gap-2">
        <input
            type="checkbox"
            checked={node.excitations === 'copy'}
            onchange={(event) =>
                commit({ excitations: event.currentTarget.checked ? 'copy' : 'first' })} />
        <span>Copy excitations</span>
    </label>
    <p class="text-muted text-xs">
        {copies == null
            ? 'The copies have no place until every field has a value and counts are whole.'
            : `${copies} copies, this one included.`}
        {#if node.kind === 'array'}
            Copy (i, j, k) moves by i, j and k steps; the contents are copy 0. Steps need not lie
            along the axes, for triangular and oblique lattices. A mask, whose size must be the
            counts, or a state expression in $i, $j and $k gives each copy a state, $m in the
            contents; state 0 is left out unless unticked. Copies meeting only at a corner are
            joined by a bridge or separated by a gap, as chosen.
        {:else if node.kind === 'mirror'}
            Its contents and their image across the plane through the origin, normal to the axis.
        {:else if node.kind === 'polar'}
            Its contents turned by 360° / count about the axis through the origin, as a rotation
            turns them.
        {:else}
            Its contents are one part; the group turns it by 360° / n about the axis through the
            origin, and its v groups also mirror it across planes holding the axis, the first
            holding {dimension === 'three'
                ? 'the first other axis (x about z or y, y about x)'
                : 'x'}. Cₛ is that mirror alone.
        {/if}
        Copies of a solid or shape fill one union of its material. Fields inside may use the copy's index
        to make copies differ: {node.kind === 'array'
            ? '$i, $j and $k, its place along each step'
            : '$n, its number'}, as in 1 + 0.2 * {node.kind === 'array' ? '$i' : '$n'}. Elements and
        outputs in it copy with it, named by their copy as load[2]. Excitations copy only with Copy
        excitations, each copy a terminal of its own, since a feed usually breaks the symmetry on
        purpose; otherwise they stay in the first copy. A simultaneous drive of a copied port drives
        every copy, its amplitude, delay and phase graded by the same indices.
    </p>
</div>
