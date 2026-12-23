<script lang="ts">
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import type { BooleanBevelString, ProjectDetails } from '$lib/generated/editor/models';
    import { bevelFaces, bevelSources, newBevel } from '$lib/booleanBevels';
    import { bevelProblems } from '$lib/booleanBevels.svelte';
    import type { BooleanInfo } from '$lib/nodes';
    import ExprInput from './ExprInput.svelte';
    import Help from './Help.svelte';

    let {
        details,
        target,
        unit,
        commit
    }: {
        details: ProjectDetails;
        /** The boolean as the server last reported it. */
        target: BooleanInfo;
        /** The project's length unit. */
        unit: string;
        /** Sends all its bevels; throws with the server's message. */
        commit: (bevels: BooleanBevelString[]) => Promise<unknown>;
    } = $props();

    const faces = $derived(bevelFaces(details, target));
    const problems = $derived(bevelProblems(details, target));
    const listId = $derived(`bevel-faces-${target.id}`);

    const edit = (change: (bevels: BooleanBevelString[]) => BooleanBevelString[]) =>
        commit(change(bevelSources(target.bevels)));
    const editBevel = (index: number, change: (bevel: BooleanBevelString) => BooleanBevelString) =>
        edit((bevels) => bevels.map((bevel, i) => (i === index ? change(bevel) : bevel)));

    function setFace(index: number, side: 0 | 1, face: string) {
        return editBevel(index, (bevel) => {
            const between = [...bevel.between];
            between[side] = face.trim();
            return { ...bevel, between };
        });
    }

    function setKind(index: number, kind: 'fillet' | 'chamfer') {
        return editBevel(index, ({ between, fillet, chamfer }) => {
            const size = fillet ?? chamfer ?? '1';
            return kind === 'fillet' ? { between, fillet: size } : { between, chamfer: size };
        });
    }

    const setSize = (index: number, size: string) =>
        editBevel(index, (bevel) =>
            bevel.fillet !== undefined ? { ...bevel, fillet: size } : { ...bevel, chamfer: size }
        );
</script>

<div class="grid gap-1">
    <span class="label flex items-center gap-1">
        Edge bevels
        <Help title="Edge bevels">
            <p>
                Round or cut an edge where two operands' faces meet: flat faces at any angle, or a
                cylinder's side across a flat face.
            </p>
        </Help>
    </span>
    <datalist id={listId}>
        {#each faces as face (face)}
            <option value={face}></option>
        {/each}
    </datalist>
    {#each target.bevels ?? [] as bevel, index (index)}
        <div class="grid gap-2 border-l pl-3">
            <div class="grid grid-cols-2 gap-2">
                {#each [0, 1] as const as side (side)}
                    <label class="flex min-w-0 flex-col gap-1">
                        <span class="text-muted text-xs">{side === 0 ? 'Face' : 'Meets face'}</span>
                        <input
                            class="control"
                            list={listId}
                            value={bevel.between[side]}
                            onchange={(event) => setFace(index, side, event.currentTarget.value)} />
                    </label>
                {/each}
            </div>
            <div class="grid grid-cols-[7rem_1fr_2rem] items-end gap-2">
                <label class="flex flex-col gap-1">
                    <span class="text-muted text-xs">Kind</span>
                    <select
                        class="control"
                        value={bevel.fillet ? 'fillet' : 'chamfer'}
                        onchange={(event) =>
                            setKind(index, event.currentTarget.value as 'fillet' | 'chamfer')}>
                        <option value="fillet">Fillet</option>
                        <option value="chamfer">Chamfer</option>
                    </select>
                </label>
                <ExprInput
                    label={bevel.fillet ? 'Radius' : 'Size'}
                    {unit}
                    info={(bevel.fillet ?? bevel.chamfer)!}
                    commit={(expression) => setSize(index, expression)} />
                <button
                    type="button"
                    class="btn btn-ghost text-muted"
                    title="Remove bevel {index}"
                    aria-label="Remove bevel {index}"
                    onclick={() => edit((bevels) => bevels.filter((_, i) => i !== index))}>
                    <Icon icon={trash} />
                </button>
            </div>
        </div>
    {/each}
    {#each problems as problem (problem)}
        <p class="text-danger text-xs">{problem}</p>
    {/each}
    <div>
        <button
            type="button"
            class="btn btn-ghost"
            disabled={faces.length < 2}
            title={faces.length < 2 ? 'Its operands name no faces to bevel' : undefined}
            onclick={() => edit((bevels) => [...bevels, newBevel(faces, '1')])}>
            <Icon icon={plus} /> Add bevel
        </button>
    </div>
</div>
