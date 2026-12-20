<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import type {
        Axis,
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

    let {
        node,
        unit,
        dimension,
        commit
    }: {
        /** A copy node as the server last reported it. */
        node: CopyInfo;
        /** The project's length unit. */
        unit: string;
        dimension: Dimension;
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
            along the axes, for triangular and oblique lattices.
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
