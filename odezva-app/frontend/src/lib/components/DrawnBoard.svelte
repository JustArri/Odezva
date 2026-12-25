<script lang="ts">
    import { untrack } from 'svelte';
    import Help from './Help.svelte';
    import ExprInput from './ExprInput.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import ShapeFields from './ShapeFields.svelte';
    import TextCell from './TextCell.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage, ok } from '$lib/api/fetch';
    import { boardView } from '$lib/boards.svelte';
    import { footprintName, pickTextFile } from '$lib/boards';
    import * as api from '$lib/generated/editor/api';
    import { intoXZ, inverse, renameAxes } from '$lib/planeFrame';
    import { select, selectGroup, selectLoad } from '$lib/selection';
    import { toSource } from '$lib/source';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { BoardInfo } from '$lib/boards';
    import type {
        Anchor,
        FootprintString,
        KicadExport,
        NodeInfo,
        NodeInput,
        NodePatch,
        PointExprInfo,
        PointString,
        ShapeExprInfo,
        ShapeString
    } from '$lib/generated/editor/models';

    let {
        store,
        board,
        node,
        unit
    }: {
        store: ProjectStore;
        /** The drawn board the node is or is in. */
        board: BoardInfo;
        /** The selected node: the board or one in it. */
        node: NodeInfo;
        unit: string;
    } = $props();

    const details = $derived(store.details!);
    const view = $derived(boardView(details, board));
    const frame = intoXZ(['x', 'y']);
    const chipSizes = ['0201', '0402', '0603', '0805', '1206'];
    /** The chip sizes, then the project's footprint files. */
    const packages = $derived([...chipSizes, ...details.footprints.map((f) => f.name)]);
    /** A package's pad numbers: a chip size's two, or its file's. */
    const padsOf = (name: string) =>
        chipSizes.includes(name)
            ? ['1', '2']
            : (details.footprints.find((f) => f.name === name)?.pads ?? []);
    let readNotes = $state<string[]>([]);
    let exported = $state<KicadExport | null>(null);

    /**
     * Adds a part's element across its first two pads, in it: an R, L or C
     * by its reference's letter, a capacitor else.
     */
    const addElement = (part: NodeInfo) =>
        attempt(async () => {
            const letter = part.name[0]?.toUpperCase();
            const value =
                letter === 'R'
                    ? { resistance: '50' }
                    : letter === 'L'
                      ? { inductance: '1' }
                      : { capacitance: '1' };
            const pads = padsOf(part.kind === 'board_part' ? (part.footprint?.package ?? '') : '');
            const id = await edits.elements.create(store, {
                name: part.name,
                parent: part.id,
                position: {
                    anchor: { node: board.id, at: `${part.name}.${pads[0] ?? '1'}` }
                },
                end: { anchor: { node: board.id, at: `${part.name}.${pads[1] ?? '2'}` } },
                circuit: { type: 'rlc', topology: 'series', ...value }
            });
            selectLoad(details.id, 'elements', id);
        });

    /** Saves `text` as a file named `name` through the browser. */
    function save(name: string, text: string) {
        const link = document.createElement('a');
        link.href = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
        link.download = name;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 1000);
    }

    /** Exports the board to KiCad: saves its footprint and symbol. */
    const exportBoard = (id: number) =>
        attempt(async () => {
            const answer = ok(await api.exportKicad(details.id, id)).data;
            save(answer.file_name, answer.footprint);
            save(answer.symbol_file_name, answer.symbol);
            exported = answer;
        });

    /** Reads a footprint file into the project and gives it to `part`. */
    const readFootprint = (part: Extract<NodeInfo, { kind: 'board_part' }>) =>
        attempt(async () => {
            const file = await pickTextFile('.kicad_mod');
            if (!file) return;
            const kept = details.footprints.some((f) => f.name === footprintName(file.content));
            if (
                kept &&
                !confirm(
                    'A footprint of this name is kept already: replace it, for every part of it?'
                )
            )
                return;
            const info = ok(
                await api.setFootprint(details.id, { file_name: file.name, content: file.content })
            ).data;
            readNotes = info.notes;
            await patch(part.id, { footprint: footprintWith(part, { package: info.name }) });
        });

    let error = $state<string | null>(null);

    async function attempt(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function patch(id: number, fields: NodePatch) {
        pending++;
        try {
            await edits.nodes.update(store, id, fields);
        } catch (failure) {
            delete sent[id];
            throw failure;
        } finally {
            pending--;
        }
    }
    const childrenOf = (id: number) =>
        details.geometry.filter((entry) => entry.parent === id).sort((a, b) => a.index - b.index);
    const parentOf = (entry: NodeInfo) =>
        details.geometry.find((other) => other.id === entry.parent);

    /** Its layers, top first, and its copper ones' names. */
    const layers = $derived(childrenOf(board.id).filter((entry) => entry.kind === 'board_layer'));
    const copperLayers = $derived(
        layers.filter((entry) => entry.kind === 'board_layer' && entry.copper).map((l) => l.name)
    );
    const pec = $derived(details.materials.find((m) => m.kind.type === 'pec')?.id ?? 1);
    const dielectric = $derived(
        details.materials.find((m) => m.kind.type === 'normal' && /fr-?4/i.test(m.name))?.id ??
            details.materials.find((m) => m.kind.type === 'normal')?.id ??
            0
    );

    /** A name not yet taken among `id`'s children: `base`, then `base2`… */
    function fresh(base: string, id: number) {
        const taken = new Set(childrenOf(id).map((entry) => entry.name));
        if (!taken.has(base)) return base;
        for (let n = 2; ; n++) if (!taken.has(`${base}${n}`)) return `${base}${n}`;
    }

    /** Every name taken among the board's parts, for a new part's reference. */
    /** The reference letter of a part added: R, C, L, or U for others. */
    let partLetter = $state('R');

    function freshReference() {
        const parts = childrenOf(board.id)
            .filter((entry) => entry.kind === 'board_parts')
            .flatMap((entry) => childrenOf(entry.id));
        const taken = new Set(parts.map((entry) => entry.name));
        for (let n = 1; ; n++) if (!taken.has(`${partLetter}${n}`)) return `${partLetter}${n}`;
    }

    const add = (parent: number, input: NodeInput) =>
        attempt(async () =>
            selectGroup(store.id, await edits.nodes.create(store, { ...input, parent }))
        );

    /**
     * Adds copper: F.Cu to a board without any, a dielectric and B.Cu
     * under a board's only copper, else In1.Cu… with a dielectric under it,
     * just above the bottom copper.
     */
    const addCopperLayer = (boardId: number) =>
        attempt(async () => {
            const own = childrenOf(boardId).filter((entry) => entry.kind === 'board_layer');
            const copper = own.filter((entry) => entry.kind === 'board_layer' && entry.copper);
            const layer = (name: string): NodeInput => ({
                kind: 'board_layer',
                name: fresh(name, boardId),
                material: pec,
                copper: true,
                parent: boardId
            });
            const dielectricLayer = (): NodeInput => ({
                kind: 'board_layer',
                name: fresh('dielectric', boardId),
                material: dielectric,
                thickness: '1.6',
                parent: boardId
            });
            if (copper.length === 0) {
                selectGroup(store.id, await edits.nodes.create(store, layer('F.Cu')));
                return;
            }
            const last = own[own.length - 1];
            if (copper.length === 1) {
                if (last.kind === 'board_layer' && last.copper)
                    await edits.nodes.create(store, dielectricLayer());
                selectGroup(store.id, await edits.nodes.create(store, layer('B.Cu')));
                return;
            }
            const bottom = copper[copper.length - 1];
            const index = bottom.index;
            // The dielectric first, so copper never touches copper.
            await edits.nodes.create(store, { ...dielectricLayer(), index } as NodeInput);
            const inner = await edits.nodes.create(store, {
                ...layer(`In${copper.length - 1}.Cu`),
                index
            } as NodeInput);
            selectGroup(store.id, inner);
        });

    const remove = (entry: NodeInfo) =>
        attempt(async () => {
            await edits.nodes.remove(store, entry.id);
            await select(store.id, 'geometry', null);
        });

    /** Whether a net is in the board's vias. */
    const inVias = (entry: NodeInfo) => parentOf(entry)?.kind === 'board_vias';

    /** The anchors a copper end or a point may sit on: pads, copper ends and vias. */
    const anchorChoices = $derived.by(() => {
        const choices: { key: string; label: string; anchor: Anchor }[] = [];
        for (const footprint of view?.footprints ?? [])
            for (const pad of footprint.pads)
                choices.push({
                    key: `${board.id}|${pad}`,
                    label: `pad ${pad}`,
                    anchor: { node: board.id, at: pad }
                });
        const visit = (id: number, path: string, depth: number) => {
            if (depth > details.geometry.length) return;
            for (const child of childrenOf(id)) {
                const here = path ? `${path}/${child.name}` : child.name;
                if (child.kind === 'copper' && child.shape.type === 'path')
                    for (const at of ['start', 'end'])
                        choices.push({
                            key: `${child.id}|${at}`,
                            label: `${here} ${at}`,
                            anchor: { node: child.id, at }
                        });
                else if (child.kind === 'via')
                    choices.push({
                        key: `${child.id}|center`,
                        label: here,
                        anchor: { node: child.id, at: 'center' }
                    });
                visit(child.id, here, depth + 1);
            }
        };
        visit(board.id, '', 0);
        return choices;
    });
    /** The board's copper paths, which a fence may run along. */
    const paths = $derived.by(() => {
        const found: { id: number; label: string }[] = [];
        const visit = (id: number, path: string, depth: number) => {
            if (depth > details.geometry.length) return;
            for (const child of childrenOf(id)) {
                const here = path ? `${path}/${child.name}` : child.name;
                if (child.kind === 'copper' && child.shape.type === 'path')
                    found.push({ id: child.id, label: here });
                visit(child.id, here, depth + 1);
            }
        };
        visit(board.id, '', 0);
        return found;
    });
    const anchorKey = (anchor: Anchor | null | undefined) =>
        anchor && typeof anchor.node === 'number' ? `${anchor.node}|${anchor.at ?? ''}` : '';
    const anchorOf = (key: string) =>
        anchorChoices.find((choice) => choice.key === key)?.anchor ?? null;

    /** A point's source with `anchor` in place of its own. */
    const pointWith = (point: PointExprInfo, anchor: Anchor | null): PointString => ({
        x: point.x?.expression ?? '0',
        y: point.y?.expression ?? '0',
        ...(anchor ? { anchor } : {})
    });
    const pointAxis = (point: PointExprInfo, axis: 'x' | 'y', value: string): PointString => ({
        ...pointWith(point, point.anchor ?? null),
        [axis]: value
    });

    /**
     * Puts a path's first or last point on `anchor`, its offsets from it
     * 0, or frees it, keeping its numbers.
     */
    function anchorEnd(
        copper: Extract<NodeInfo, { kind: 'copper' }>,
        end: 'start' | 'end',
        anchor: Anchor | null
    ) {
        if (!anchor) return patch(copper.id, { [end]: null });
        const shape = toSource(copper.shape) as ShapeString;
        if (shape.type !== 'path') return patch(copper.id, { [end]: anchor });
        const points = [...shape.points];
        const k = end === 'start' ? 0 : points.length - 1;
        points[k] = { ...points[k], x: '0', y: '0' };
        return patch(copper.id, { [end]: anchor, shape: { ...shape, points } });
    }

    const shapeOf = (shape: ShapeExprInfo) => renameAxes(shape, frame);
    const shapeBack = (shape: ShapeString) => renameAxes(shape, inverse(frame));

    /** A part's footprint as a request, with `change` applied. */
    /**
     * The footprints sent and not yet back, by part, with the revision
     * they were sent at: a quick second edit builds on the first.
     */
    let sent = $state<Record<number, { footprint: FootprintString; revision: number }>>({});
    let pending = $state(0);
    $effect(() => {
        const revision = details.revision;
        if (pending === 0)
            untrack(() => {
                for (const [id, entry] of Object.entries(sent))
                    if (revision > entry.revision) delete sent[Number(id)];
            });
    });

    function footprintWith(
        entry: Extract<NodeInfo, { kind: 'board_part' }>,
        change: Partial<FootprintString> | ((base: FootprintString) => Partial<FootprintString>)
    ): FootprintString {
        const own = entry.footprint!;
        const base: FootprintString = sent[entry.id]?.footprint ?? {
            package: own.package,
            layer: own.layer,
            position: pointWith(own.position, own.position.anchor ?? null),
            ...(own.angle ? { angle: own.angle.expression } : {}),
            pads: { ...(own.pads ?? {}) }
        };
        const changed = typeof change === 'function' ? change(base) : change;
        const footprint = { ...base, pads: { ...(base.pads ?? {}) }, ...changed };
        sent[entry.id] = { footprint, revision: details.revision };
        return footprint;
    }

    const kindTitle: Record<string, string> = {
        board: 'Drawn board',
        board_layer: 'Board layer',
        board_net: 'Net',
        board_vias: 'Vias',
        board_parts: 'Parts',
        board_part: 'Part',
        copper: 'Copper',
        via: 'Via',
        zone: 'Zone',
        via_fence: 'Via fence'
    };

    const kindHelp: Record<string, string> = {
        board: 'A board drawn here: its outline, and in it the layers top down, the vias and the parts. Bottom copper sits at z = 0; copper takes no height of its own.',
        board_layer:
            'A layer of the stackup: copper holds nets, a dielectric is the outline extruded through its thickness.',
        board_net:
            'The copper of one net on its layer, or the vias of one net. Its name is the net’s name: copper of nets of one name joins up across layers, and zones keep clear of other nets. Add copper, a zone or a fence to it here, or draw them in the layout view with this net chosen.',
        board_vias: 'The board’s plated holes, by net.',
        board_parts: 'The board’s footprints, by reference.',
        board_part:
            'A footprint: a built-in chip size, or a KiCad footprint file read into the project (its pads only). Its pads are named by reference and number (R1.1). Its element sits across its pads: Add its element makes one.',
        copper: 'A piece of copper on its net’s layer: a path’s ends may sit on pads, other copper ends or vias.',
        via: 'A plated hole from one copper layer to another, with a pad on each.',
        zone: 'A copper fill of its net: its outline or the whole board, less other nets’ copper grown by its clearance.',
        via_fence:
            'Vias of its net in rows beside a trace, every pitch from end to end; a via too near other nets’ copper is left out.'
    };
</script>

<div class="grid max-w-2xl gap-5 p-5">
    <div class="flex flex-wrap items-end gap-3">
        <div class="flex min-w-48 flex-1 flex-col gap-1">
            <span class="label flex items-center gap-1">
                Name
                <Help title={kindTitle[node.kind] ?? 'Drawn board'}>
                    <p>{kindHelp[node.kind] ?? ''}</p>
                </Help>
            </span>
            <TextCell
                boxed
                label="Name"
                value={node.name}
                commit={(name) =>
                    patch(node.id, {
                        name: name.trim(),
                        ...(node.kind === 'board_net' ? { net: name.trim() } : {})
                    })} />
        </div>
        <button type="button" class="btn btn-danger" onclick={() => remove(node)}>Delete</button>
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}

    {#if node.kind === 'board'}
        <section class="grid gap-2">
            <span class="label">Outline, x and y</span>
            {#if node.outline}
                {@const outline = node.outline}
                <ShapeFields
                    shape={shapeOf(outline)}
                    {unit}
                    axes={{ x: 'x', z: 'y' }}
                    commit={(shape) => patch(node.id, { outline: shapeBack(shape) })} />
            {/if}
            <OptionalExpr
                label="Clearance"
                {unit}
                info={node.clearance ?? undefined}
                fallback="0.2 mm"
                initial="0.2"
                clearLabel="Use 0.2 mm"
                commit={(value) => patch(node.id, { clearance: value ?? null })}>
                {#snippet help()}
                    The least gap between copper of two nets on a layer. Closer copper is a warning,
                    touching copper a short; they show in Issues and as crosses in the layout view,
                    and never stop a run.
                {/snippet}
            </OptionalExpr>
        </section>
        <section class="grid gap-1">
            <span class="label">Stackup, top first</span>
            {#each view?.layers ?? [] as layer (layer.name)}
                <p class="text-sm tabular-nums">
                    {layer.name} · {layer.copper ? 'copper' : (layer.material ?? 'dielectric')} ·
                    {layer.copper
                        ? `at ${+layer.top.toPrecision(4)} ${unit}`
                        : `${+(layer.top - layer.bottom).toPrecision(4)} ${unit}`}
                </p>
            {/each}
            {#each view?.notes ?? [] as note, k (k)}
                <p class="text-danger text-xs">{note}</p>
            {/each}
        </section>
        <div class="flex flex-wrap gap-2">
            <button
                type="button"
                class="btn btn-sm"
                title="Top copper first, then bottom copper under a dielectric, then inner layers above the bottom one"
                onclick={() => addCopperLayer(node.id)}>
                Add a copper layer
            </button>
            <button
                type="button"
                class="btn btn-sm"
                onclick={() =>
                    add(node.id, {
                        kind: 'board_layer',
                        name: fresh('dielectric', node.id),
                        material: dielectric,
                        thickness: '1.6'
                    })}>
                Add a dielectric
            </button>
            {#if !childrenOf(node.id).some((entry) => entry.kind === 'board_vias')}
                <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() => add(node.id, { kind: 'board_vias', name: 'vias' })}>
                    Add vias
                </button>
            {/if}
            {#if !childrenOf(node.id).some((entry) => entry.kind === 'board_parts')}
                <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() => add(node.id, { kind: 'board_parts', name: 'parts' })}>
                    Add parts
                </button>
            {/if}
            <button
                type="button"
                class="btn btn-sm"
                title="Save a KiCad footprint holding each net's copper as pads, and a symbol with a pin per net"
                onclick={() => exportBoard(node.id)}>
                Export to KiCad
            </button>
        </div>
        {#if exported}
            <section class="grid gap-1 text-xs">
                <span class="label">
                    Downloaded {exported.file_name} and {exported.symbol_file_name}, as the browser
                    saves downloads
                </span>
                {#each exported.notes as note, k (k)}
                    <p class="text-muted">{note}.</p>
                {/each}
                {#if exported.parts.length}
                    <p class="text-muted">
                        Place each part beside the footprint, from its anchor, mm, y down:
                    </p>
                    <table
                        class="whitespace-nowrap tabular-nums [&_td]:pr-3 [&_th]:pr-3 [&_th]:font-normal">
                        <thead>
                            <tr class="text-muted text-left">
                                <th>Ref</th>
                                <th>Footprint</th>
                                <th>Value</th>
                                <th>Side</th>
                                <th>x</th>
                                <th>y</th>
                                <th>Angle</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each exported.parts as part (part.reference)}
                                <tr>
                                    <td>{part.reference}</td>
                                    <td>{part.footprint}</td>
                                    <td>{part.value ?? ''}</td>
                                    <td>{part.layer}</td>
                                    <td>{+part.x.toFixed(4)}</td>
                                    <td>{+part.y.toFixed(4)}</td>
                                    <td>{+part.angle.toFixed(2)}°</td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                {/if}
            </section>
        {/if}
    {:else if node.kind === 'board_layer'}
        {@const layer = node}
        <div class="grid grid-cols-[minmax(0,1fr)_auto] items-end gap-3">
            <label class="flex min-w-0 flex-col gap-1">
                <span class="label">Material</span>
                <select
                    class="control"
                    value={layer.material}
                    onchange={(event) =>
                        attempt(() =>
                            patch(layer.id, { material: Number(event.currentTarget.value) })
                        )}>
                    {#each details.materials as material (material.id)}
                        <option value={material.id}>{material.name}</option>
                    {/each}
                </select>
            </label>
            <label class="flex items-center gap-2 text-sm">
                <input
                    type="checkbox"
                    checked={!!layer.copper}
                    onchange={(event) =>
                        attempt(() => patch(layer.id, { copper: event.currentTarget.checked }))} />
                Copper
            </label>
        </div>
        <div>
            <OptionalExpr
                label="Thickness"
                {unit}
                info={layer.thickness ?? undefined}
                fallback={layer.copper ? 'none' : 'needed'}
                initial={layer.copper ? '0.035' : '1.6'}
                clearLabel="No thickness"
                commit={(thickness) => patch(layer.id, { thickness: thickness ?? null })} />
        </div>
        {#if layer.copper}
            <div>
                <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() =>
                        add(layer.id, {
                            kind: 'board_net',
                            name: fresh('net', layer.id),
                            net: fresh('net', layer.id)
                        })}>
                    Add a net
                </button>
            </div>
        {/if}
    {:else if node.kind === 'board_vias'}
        <div>
            <button
                type="button"
                class="btn btn-sm"
                onclick={() =>
                    add(node.id, {
                        kind: 'board_net',
                        name: fresh('net', node.id),
                        net: fresh('net', node.id)
                    })}>
                Add a net
            </button>
        </div>
    {:else if node.kind === 'board_net'}
        <div class="flex flex-wrap gap-2">
            {#if inVias(node)}
                <button
                    type="button"
                    class="btn btn-sm"
                    disabled={copperLayers.length < 2}
                    onclick={() =>
                        add(node.id, {
                            kind: 'via',
                            name: fresh('via', node.id),
                            position: { x: '0', y: '0' },
                            drill: '0.3',
                            size: '0.6',
                            from: copperLayers[0],
                            to: copperLayers[copperLayers.length - 1]
                        })}>
                    Add a via
                </button>
                <button
                    type="button"
                    class="btn btn-sm"
                    disabled={copperLayers.length < 2 || !paths.length}
                    title={paths.length ? '' : 'A fence runs along a trace: draw one first'}
                    onclick={() =>
                        add(node.id, {
                            kind: 'via_fence',
                            name: fresh('fence', node.id),
                            along: paths[0].id,
                            pitch: '1.5',
                            offset: '1.5',
                            drill: '0.3',
                            size: '0.6',
                            from: copperLayers[0],
                            to: copperLayers[copperLayers.length - 1]
                        })}>
                    Add a via fence
                </button>
            {:else}
                <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() =>
                        add(node.id, {
                            kind: 'copper',
                            name: fresh('trace', node.id),
                            shape: {
                                type: 'path',
                                width: '1',
                                points: [
                                    { x: '0', y: '0' },
                                    { x: '10', y: '0' }
                                ]
                            }
                        })}>
                    Add a trace
                </button>
                <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() =>
                        add(node.id, {
                            kind: 'copper',
                            name: fresh('copper', node.id),
                            shape: {
                                type: 'polygon',
                                points: [
                                    { x: '0', y: '0' },
                                    { x: '5', y: '0' },
                                    { x: '5', y: '5' },
                                    { x: '0', y: '5' }
                                ]
                            }
                        })}>
                    Add a polygon
                </button>
                <button
                    type="button"
                    class="btn btn-sm"
                    onclick={() =>
                        add(node.id, {
                            kind: 'zone',
                            name: fresh('zone', node.id),
                            clearance: '0.3'
                        })}>
                    Add a zone
                </button>
            {/if}
        </div>
    {:else if node.kind === 'copper'}
        {@const copper = node}
        <ShapeFields
            shape={shapeOf(copper.shape)}
            {unit}
            axes={{ x: 'x', z: 'y' }}
            commit={(shape) => patch(copper.id, { shape: shapeBack(shape) })} />
        {#if copper.shape.type === 'path'}
            <div class="grid grid-cols-2 gap-3">
                {#each ['start', 'end'] as const as end (end)}
                    <label class="flex flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            {end === 'start' ? 'First point on' : 'Last point on'}
                            <Help title="Anchored ends">
                                <p>
                                    The point sits on the pad, copper end or via, moved by its own x
                                    and y, and follows it when it moves. Anchoring it sets its x and
                                    y to 0.
                                </p>
                            </Help>
                        </span>
                        <select
                            class="control"
                            value={anchorKey(copper[end])}
                            onchange={(event) =>
                                attempt(() =>
                                    anchorEnd(copper, end, anchorOf(event.currentTarget.value))
                                )}>
                            <option value="">Nothing: coordinates</option>
                            {#each anchorChoices.filter((choice) => choice.anchor.node !== copper.id) as choice (choice.key)}
                                <option value={choice.key}>{choice.label}</option>
                            {/each}
                        </select>
                    </label>
                {/each}
            </div>
        {/if}
    {:else if node.kind === 'via'}
        {@const via = node}
        <div class="grid grid-cols-3 gap-3">
            <label class="flex flex-col gap-1">
                <span class="label">On</span>
                <select
                    class="control"
                    value={anchorKey(via.position.anchor)}
                    onchange={(event) =>
                        attempt(() =>
                            patch(via.id, {
                                position: pointWith(
                                    via.position,
                                    anchorOf(event.currentTarget.value)
                                )
                            })
                        )}>
                    <option value="">Nothing: coordinates</option>
                    {#each anchorChoices.filter((choice) => choice.anchor.node !== via.id) as choice (choice.key)}
                        <option value={choice.key}>{choice.label}</option>
                    {/each}
                </select>
            </label>
            {#each ['x', 'y'] as const as axis (axis)}
                <ExprInput
                    label={axis}
                    {unit}
                    info={via.position[axis] ?? undefined}
                    commit={(value) =>
                        patch(via.id, { position: pointAxis(via.position, axis, value) })} />
            {/each}
            <ExprInput
                label="Drill"
                {unit}
                info={via.drill}
                commit={(drill) => patch(via.id, { drill })} />
            <ExprInput
                label="Pad size"
                {unit}
                info={via.size}
                commit={(size) => patch(via.id, { size })} />
            <div></div>
            {#each ['from', 'to'] as const as end (end)}
                <label class="flex flex-col gap-1">
                    <span class="label">{end === 'from' ? 'From' : 'To'}</span>
                    <select
                        class="control"
                        value={via[end]}
                        onchange={(event) =>
                            attempt(() => patch(via.id, { [end]: event.currentTarget.value }))}>
                        {#each copperLayers as layer (layer)}
                            <option value={layer}>{layer}</option>
                        {/each}
                    </select>
                </label>
            {/each}
        </div>
    {:else if node.kind === 'zone'}
        {@const zone = node}
        <label class="flex items-center gap-2">
            <input
                type="checkbox"
                class="checkbox"
                checked={!zone.outline}
                onchange={(event) =>
                    attempt(() =>
                        patch(zone.id, {
                            outline: event.currentTarget.checked
                                ? null
                                : {
                                      type: 'box',
                                      min: { x: '0', y: '0' },
                                      max: { x: '5', y: '5' }
                                  }
                        })
                    )} />
            <span>Fill the whole board</span>
        </label>
        {#if zone.outline}
            <ShapeFields
                shape={shapeOf(zone.outline)}
                {unit}
                axes={{ x: 'x', z: 'y' }}
                commit={(shape) => patch(zone.id, { outline: shapeBack(shape) })} />
        {/if}
        <div class="grid grid-cols-3 gap-3">
            <ExprInput
                label="Clearance"
                {unit}
                info={zone.clearance}
                commit={(clearance) => patch(zone.id, { clearance })} />
            <label class="flex flex-col gap-1">
                <span class="label flex items-center gap-1">
                    Joins its net
                    <Help title="Joining its own net">
                        <p>
                            Solid fills up to its net's copper. Thermal keeps a gap around its net's
                            pads and vias, crossed by four spokes; traces join solid. None keeps its
                            clearance from its net's copper too.
                        </p>
                    </Help>
                </span>
                <select
                    class="control"
                    value={zone.connect ?? 'solid'}
                    onchange={(event) => {
                        const connect = event.currentTarget.value as 'solid' | 'thermal' | 'none';
                        attempt(() =>
                            patch(zone.id, {
                                connect,
                                ...(connect === 'thermal' && !zone.spoke_width
                                    ? { spoke_width: '0.3' }
                                    : {})
                            })
                        );
                    }}>
                    <option value="solid">Solid</option>
                    <option value="thermal">Thermal spokes</option>
                    <option value="none">None</option>
                </select>
            </label>
            <OptionalExpr
                label="Min width"
                {unit}
                info={zone.min_width ?? undefined}
                fallback="keep every part"
                initial="0.25"
                clearLabel="Keep every part"
                commit={(value) => patch(zone.id, { min_width: value ?? null })} />
            {#if zone.connect === 'thermal'}
                <ExprInput
                    label="Spoke width"
                    {unit}
                    info={zone.spoke_width ?? undefined}
                    commit={(spoke_width) => patch(zone.id, { spoke_width })} />
                <OptionalExpr
                    label="Thermal gap"
                    {unit}
                    info={zone.thermal_gap ?? undefined}
                    fallback="the clearance"
                    initial={zone.clearance.expression}
                    clearLabel="Use the clearance"
                    commit={(value) => patch(zone.id, { thermal_gap: value ?? null })} />
            {/if}
        </div>
    {:else if node.kind === 'via_fence'}
        {@const fence = node}
        <div class="grid grid-cols-3 gap-3">
            <label class="col-span-2 flex flex-col gap-1">
                <span class="label">Along</span>
                <select
                    class="control"
                    value={typeof fence.along === 'number' ? fence.along : ''}
                    onchange={(event) =>
                        attempt(() =>
                            patch(fence.id, { along: Number(event.currentTarget.value) })
                        )}>
                    {#each paths as path (path.id)}
                        <option value={path.id}>{path.label}</option>
                    {/each}
                </select>
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">Rows</span>
                <select
                    class="control"
                    value={fence.rows ?? 'both'}
                    onchange={(event) =>
                        attempt(() =>
                            patch(fence.id, {
                                rows: event.currentTarget.value as 'both' | 'left' | 'right'
                            })
                        )}>
                    <option value="both">Both sides</option>
                    <option value="left">Left</option>
                    <option value="right">Right</option>
                </select>
            </label>
            <ExprInput
                label="Pitch"
                {unit}
                info={fence.pitch}
                commit={(pitch) => patch(fence.id, { pitch })} />
            <ExprInput
                label="Offset"
                {unit}
                info={fence.offset}
                commit={(offset) => patch(fence.id, { offset })} />
            <OptionalExpr
                label="Clearance"
                {unit}
                info={fence.clearance ?? undefined}
                fallback="none: only no overlap"
                initial="0.2"
                clearLabel="No clearance"
                commit={(value) => patch(fence.id, { clearance: value ?? null })} />
            <ExprInput
                label="Drill"
                {unit}
                info={fence.drill}
                commit={(drill) => patch(fence.id, { drill })} />
            <ExprInput
                label="Pad size"
                {unit}
                info={fence.size}
                commit={(size) => patch(fence.id, { size })} />
            <div></div>
            {#each ['from', 'to'] as const as end (end)}
                <label class="flex flex-col gap-1">
                    <span class="label">{end === 'from' ? 'From' : 'To'}</span>
                    <select
                        class="control"
                        value={fence[end]}
                        onchange={(event) =>
                            attempt(() => patch(fence.id, { [end]: event.currentTarget.value }))}>
                        {#each copperLayers as layer (layer)}
                            <option value={layer}>{layer}</option>
                        {/each}
                    </select>
                </label>
            {/each}
        </div>
    {:else if node.kind === 'board_parts'}
        <div class="flex items-center gap-2">
            <select class="input input-sm w-auto" aria-label="Part" bind:value={partLetter}>
                <option value="R">Resistor (R)</option>
                <option value="C">Capacitor (C)</option>
                <option value="L">Inductor (L)</option>
                <option value="U">Other (U)</option>
            </select>
            <button
                type="button"
                class="btn btn-sm"
                disabled={!copperLayers.length}
                onclick={() =>
                    add(node.id, {
                        kind: 'board_part',
                        name: freshReference(),
                        footprint: {
                            package: '0402',
                            layer: copperLayers[0],
                            position: { x: '0', y: '0' },
                            pads: {}
                        }
                    })}>
                Add a part
            </button>
        </div>
        {#if details.footprints.length}
            <div class="grid gap-1">
                <span class="label">Footprint files</span>
                {#each details.footprints as file (file.name)}
                    <div class="flex items-center gap-2 text-xs">
                        <span class="font-medium">{file.name}</span>
                        <span class="text-muted">
                            {file.file_name} · {file.pads.length} pads · {file.parts.length
                                ? `${file.parts.length} part${file.parts.length > 1 ? 's' : ''}`
                                : 'unused'}
                        </span>
                        <button
                            type="button"
                            class="btn btn-ghost btn-sm ml-auto"
                            disabled={file.parts.length > 0}
                            title={file.parts.length
                                ? 'Parts use it'
                                : 'Remove it from the project'}
                            onclick={() =>
                                attempt(async () =>
                                    ok(await api.deleteFootprint(details.id, file.name))
                                )}>
                            Remove
                        </button>
                    </div>
                {/each}
            </div>
        {/if}
    {:else if node.kind === 'board_part' && node.footprint}
        {@const part = node}
        {@const footprint = node.footprint}
        <div class="grid grid-cols-3 gap-3">
            <label class="flex flex-col gap-1">
                <span class="label">Footprint</span>
                <select
                    class="control"
                    value={footprint.package}
                    onchange={(event) =>
                        attempt(() =>
                            patch(part.id, {
                                footprint: footprintWith(part, {
                                    package: event.currentTarget.value
                                })
                            })
                        )}>
                    {#each packages.includes(footprint.package) ? packages : [...packages, footprint.package] as name (name)}
                        <option value={name}>{name}</option>
                    {/each}
                </select>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm self-start px-0"
                    title="A KiCad footprint (.kicad_mod): its pads, kept in the project by its name"
                    onclick={() => readFootprint(part)}>
                    Read a footprint file…
                </button>
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">Layer</span>
                <select
                    class="control"
                    value={footprint.layer}
                    onchange={(event) =>
                        attempt(() =>
                            patch(part.id, {
                                footprint: footprintWith(part, {
                                    layer: event.currentTarget.value
                                })
                            })
                        )}>
                    {#each copperLayers as layer (layer)}
                        <option value={layer}>{layer}</option>
                    {/each}
                </select>
            </label>
            <ExprInput
                label="Angle"
                unit="°"
                info={footprint.angle ?? undefined}
                commit={(angle) => patch(part.id, { footprint: footprintWith(part, { angle }) })} />
            {#each ['x', 'y'] as const as axis (axis)}
                <ExprInput
                    label={axis}
                    {unit}
                    info={footprint.position[axis] ?? undefined}
                    commit={(value) =>
                        patch(part.id, {
                            footprint: footprintWith(part, (base) => ({
                                position: { ...base.position, [axis]: value }
                            }))
                        })} />
            {/each}
            <div></div>
            {#each padsOf(footprint.package) as pad (pad)}
                <div class="flex flex-col gap-1">
                    <span class="label">Pad {part.name}.{pad} net</span>
                    <TextCell
                        boxed
                        label="Pad {pad} net"
                        value={footprint.pads?.[pad] ?? ''}
                        commit={(net) =>
                            patch(part.id, {
                                footprint: footprintWith(part, (base) => ({
                                    pads: { ...(base.pads ?? {}), [pad]: net.trim() }
                                }))
                            })} />
                </div>
            {/each}
        </div>
        {#if readNotes.length}
            <p class="text-muted text-xs">Read: {readNotes.join('; ')}.</p>
        {/if}
        {@const element = details.elements.find((entry) => entry.parent === part.id)}
        <div class="flex items-center gap-2 text-xs">
            {#if element}
                <span class="text-muted">Its element:</span>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    onclick={() => selectLoad(details.id, 'elements', element.id)}>
                    {element.name}
                </button>
            {:else}
                <button type="button" class="btn btn-sm" onclick={() => addElement(part)}>
                    Add its element
                </button>
                <span class="text-muted">
                    from pad {part.name}.1 to {part.name}.2: an R, L or C by its reference's letter,
                    to change to any circuit or block.
                </span>
            {/if}
        </div>
    {/if}
</div>
