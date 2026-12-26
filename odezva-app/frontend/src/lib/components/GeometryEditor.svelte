<script lang="ts">
    import { drawn, entryStarts, linearInU } from '$lib/stretches';
    import Icon from '@iconify/svelte';
    import { tick, untrack } from 'svelte';
    import { nodeBox } from '$lib/nodeBounds';
    import boxIcon from '@iconify-icons/lucide/box';
    import anchorIcon from '@iconify-icons/lucide/anchor';
    import offsetIcon from '@iconify-icons/lucide/expand';
    import shellIcon from '@iconify-icons/lucide/box-select';
    import topLevelIcon from '@iconify-icons/lucide/arrow-up-to-line';
    import squareIcon from '@iconify-icons/lucide/square';
    import pointerBan from '@iconify-icons/lucide/mouse-pointer-ban';
    import eye from '@iconify-icons/lucide/eye';
    import eyeOff from '@iconify-icons/lucide/eye-off';
    import pointer from '@iconify-icons/lucide/mouse-pointer';
    import power from '@iconify-icons/lucide/power';
    import powerOff from '@iconify-icons/lucide/power-off';
    import plus from '@iconify-icons/lucide/plus';
    import chevron from '@iconify-icons/lucide/chevron-right';
    import shapes from '@iconify-icons/lucide/shapes';
    import unite from '@iconify-icons/lucide/squares-unite';
    import subtract from '@iconify-icons/lucide/squares-subtract';
    import intersect from '@iconify-icons/lucide/squares-intersect';
    import gridIcon from '@iconify-icons/lucide/grid-3x3';
    import mirrorIcon from '@iconify-icons/lucide/flip-horizontal-2';
    import polarIcon from '@iconify-icons/lucide/rotate-cw';
    import reimportIcon from '@iconify-icons/lucide/refresh-cw';
    import symmetricIcon from '@iconify-icons/lucide/snowflake';
    import sheetIcon from '@iconify-icons/lucide/square';
    import wireIcon from '@iconify-icons/lucide/spline';
    import polygonIcon from '@iconify-icons/lucide/pentagon';
    import boardIcon from '@iconify-icons/lucide/circuit-board';
    import minus from '@iconify-icons/lucide/minus';
    import ellipsis from '@iconify-icons/lucide/ellipsis';
    import extrudeIcon from '@iconify-icons/lucide/arrow-up-from-line';
    import revolveIcon from '@iconify-icons/lucide/rotate-3d';
    import loftIcon from '@iconify-icons/lucide/cone';
    import layerIcon from '@iconify-icons/lucide/layers';
    import trashIcon from '@iconify-icons/lucide/trash-2';
    import closeIcon from '@iconify-icons/lucide/x';
    import elementIcon from '@iconify-icons/lucide/zap';
    import excitationIcon from '@iconify-icons/lucide/radio-tower';
    import outputIcon from '@iconify-icons/lucide/scan-line';
    import netIcon from '@iconify-icons/lucide/spline';
    import viasIcon from '@iconify-icons/lucide/circle-dot';
    import copperIcon from '@iconify-icons/lucide/spline';
    import viaIcon from '@iconify-icons/lucide/disc';
    import zoneIcon from '@iconify-icons/lucide/paint-bucket';
    import fenceIcon from '@iconify-icons/lucide/fence';
    import partsIcon from '@iconify-icons/lucide/component';
    import partIcon from '@iconify-icons/lucide/microchip';
    import { profileHolder, isSweep, sweptSheet, type LoftInfo, type SweepInfo } from '$lib/swept';
    import { surfaceProblems } from '$lib/surfaces.svelte';
    import { openFaces } from '$lib/surfaces';
    import { toSource } from '$lib/source';
    import * as edits from '$lib/edits';
    import { removeNodes, setNodesEnabled } from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        BoardView,
        LayerView,
        NodeInfo,
        NodePatch,
        Operation
    } from '$lib/generated/editor/models';
    import {
        appendConductor,
        appendGroup,
        appendObject,
        combine,
        deleteGroup,
        deleteObject,
        wrapInCopies,
        wrapIn,
        sweepSheet,
        loftable,
        loftSheets,
        type CopyKind
    } from '$lib/objects';
    import CopyFields from './CopyFields.svelte';
    import {
        fillerAround,
        holdersOf,
        isOperand,
        kindLabel,
        objectNoun,
        nodeOf,
        objectOf,
        operationLabels,
        type HolderInfo,
        type ObjectInfo,
        type WrapInfo
    } from '$lib/nodes';
    import { interval, objectSpans, zRange } from '$lib/geometry';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import {
        select,
        selectGroup,
        selectLoad,
        selectedGroup,
        selectedId,
        selectedLoad,
        type LoadSection
    } from '$lib/selection';
    import ElementsEditor from './ElementsEditor.svelte';
    import ExcitationsEditor from './ExcitationsEditor.svelte';
    import OutputsEditor from './OutputsEditor.svelte';
    import { ancestors } from '$lib/transform';
    import { grouped } from '$lib/state/history.svelte';
    import type { TreeFilters } from '$lib/state/ui.svelte';
    import { loadsIn, type Load } from '$lib/anchors';
    import { cssColor } from '$lib/materials';
    import { shapeSource, shapeSummary, vertexSource } from '$lib/shapes';
    import {
        children,
        groupContentBounds,
        isCollapsed,
        unfoldedTo,
        isInside,
        middle,
        shapeBounds,
        treeRows,
        type Row
    } from '$lib/tree';
    import { formPane, formWidth, workspaceCanvas } from '$lib/state/workspace';
    import PaneResizer from './PaneResizer.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import ShapeFields from './ShapeFields.svelte';
    import { intoXZ, inverse, renameAxes } from '$lib/planeFrame';
    import { solidSummary } from '$lib/solids';
    import BooleanBevels from './BooleanBevels.svelte';
    import TransformFields from './TransformFields.svelte';
    import PlaceFields from './PlaceFields.svelte';
    import WorkspaceCanvas from './WorkspaceCanvas.svelte';
    import { formatNumber, lengthUnits } from '$lib/units';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';
    import { setupsLeavingOut } from '$lib/leaveOut';
    import { tagsOf } from '$lib/tags.svelte';
    import { isLoadOfTag, isOfTag, parseTags } from '$lib/tags';
    import {
        conductorMaterial,
        conductorSummary,
        isConductor,
        type ConductorInfo
    } from '$lib/conductors';
    import { boardError, boardView, loadBoards } from '$lib/boards.svelte';
    import {
        boardChild,
        drawnBoardOf,
        isDrawnBoard,
        isBoard,
        isBoardLeaf,
        isOfBoard,
        ownTags,
        pickBoardFile,
        type BoardInfo,
        type BoardLayerInfo
    } from '$lib/boards';
    import { loadMeshes, meshError, meshView } from '$lib/meshes.svelte';
    import { isMesh, meshSummary, pickMeshFile, type MeshInfo } from '$lib/meshes';
    import meshIcon from '@iconify-icons/lucide/pyramid';
    import * as api from '$lib/generated/editor/api';
    import { ok } from '$lib/api/fetch';
    import { profileAxes } from '$lib/solids';
    import type {
        Axis,
        ExprInfo,
        ShapeString,
        ShellSide,
        VertexString
    } from '$lib/generated/editor/models';
    import OptionalExpr from './OptionalExpr.svelte';
    import Help from './Help.svelte';
    import BoardParts from './BoardParts.svelte';
    import DrawnBoard from './DrawnBoard.svelte';
    import { freshName } from '$lib/materials';
    import { modelState } from '$lib/partModels';

    let { store }: { store: ProjectStore } = $props();

    const canvas = workspaceCanvas();
    const details = $derived(store.details!);
    const holders = $derived(holdersOf(details));
    const object = $derived(objectOf(details, selectedId()) ?? null);
    const conductor = $derived.by(() => {
        const node = details.geometry.find((entry) => entry.id === selectedId());
        return node && isConductor(node) ? node : null;
    });
    const meshNode = $derived.by(() => {
        const node = details.geometry.find((entry) => entry.id === selectedId());
        return node && isMesh(node) ? node : null;
    });
    const group = $derived(holders.find((entry) => entry.id === selectedGroup()) ?? null);
    const unit = $derived(lengthUnits[details.units.length]);
    const flat = $derived(details.domain.dimension === 'two');
    const space = $derived(details.domain.dimension === 'three');
    // 1D models have no booleans.
    const booleans = $derived(flat || space);
    const noun = $derived(objectNoun(details.domain.dimension));
    const label = (kind: NodeInfo['kind']) => kindLabel(kind, details.domain.dimension);
    const materialOf = (id: number | null | undefined) =>
        details.materials.find((material) => material.id === id);
    const operationIcons = { union: unite, subtract, intersect };
    const conductorIcons = { sheet: sheetIcon, wire: wireIcon, board: boardIcon };
    const addIcons = { sheet: sheetIcon, polygon: polygonIcon, wire: wireIcon };
    const addTitles = {
        sheet: 'Add a sheet: a conductor of no thickness',
        polygon: 'Add a polygon sheet, its points yours to set',
        wire: 'Add a thin wire'
    };
    const addLabels = {
        sheet: 'Add a sheet',
        polygon: 'Add a polygon sheet',
        wire: 'Add a wire'
    };
    /** Materials a sheet or a wire may be of: conductors. */
    const conductors = $derived(
        details.materials.filter((m) => m.kind.type === 'pec' || m.kind.type === 'lossy_metal')
    );
    const copyIcons = {
        array: gridIcon,
        mirror: mirrorIcon,
        polar: polarIcon,
        symmetric: symmetricIcon
    } as const;
    const holderIcons = {
        ...copyIcons,
        extrude: extrudeIcon,
        revolve: revolveIcon,
        loft: loftIcon,
        offset: offsetIcon,
        shell: shellIcon,
        board_layer: layerIcon,
        board_net: netIcon,
        board_vias: viasIcon,
        board_parts: partsIcon,
        board_part: partIcon,
        copper: copperIcon,
        zone: zoneIcon,
        via: viaIcon,
        via_fence: fenceIcon
    } as const;
    // 1D projects copy along z only: arrays and mirrors.
    const copyKinds = $derived<CopyKind[]>(
        booleans ? ['array', 'mirror', 'polar', 'symmetric'] : ['array', 'mirror']
    );

    $effect(() => loadBoards(details));

    const tags = $derived(tagsOf(details));
    /** The tag whose nodes the tree shows, the others dimmed. */
    let shownTag = $state<string | null>(null);
    const shown = $derived(tags.find((info) => info.tag === shownTag) ?? null);
    const dimmed = (id: number) => shown != null && !isOfTag(details, shown, id);
    const switchTag = (tag: string, enabled: boolean) =>
        attempt(() => edits.setTagEnabled(store, tag, enabled));
    /** What the last import or re-import left out, and why. */
    let boardNotes = $state<string[]>([]);

    /**
     * The board file picked, while the import asks what to make parameters
     * of; with `board`, a re-import of that board.
     */
    let pickedBoard = $state<{
        name: string;
        content: string;
        board: BoardInfo | null;
        /** The file's stackup, as an overview. */
        view: BoardView;
    } | null>(null);
    let boardChoice = $state({ thickness: true, copper: true, dielectric: true, parts: true });
    let boardDialog = $state<HTMLDialogElement>();

    const importBoard = () =>
        attempt(async () => {
            const file = await pickBoardFile();
            if (!file) return;
            pickedBoard = { ...file, board: null, view: await previewOf(file) };
            boardDialog?.showModal();
        });

    /** A board file read without importing it. */
    const previewOf = async (file: { name: string; content: string }) =>
        ok(
            await api.previewBoard(store.id, {
                file_name: file.name,
                content: file.content
            })
        ).data;

    /** Which kinds of `pcb_` parameters a board has now. */
    function boardParameters(board: BoardInfo) {
        const layers = details.geometry.filter(
            (node): node is BoardLayerInfo =>
                node.parent === board.id && node.kind === 'board_layer'
        );
        const stackup = layers.flatMap((layer) =>
            layer.thickness ? [layer.thickness.expression.trim()] : []
        );
        const dielectric = layers.some(({ material: id }) => {
            const kind = materialOf(id)?.kind;
            return (
                kind?.type === 'normal' && kind.epsilon_r.expression.trim().startsWith('pcb_er_')
            );
        });
        // Its parts' elements, on the part nodes under its parts node.
        const holders = new Set(
            details.geometry
                .filter((node) => node.parent === board.id && node.kind === 'board_parts')
                .flatMap((parts) =>
                    details.geometry.filter((node) => node.parent === parts.id).map((n) => n.id)
                )
        );
        const parts = details.elements.some((element) => {
            if (typeof element.parent !== 'number' || !holders.has(element.parent)) return false;
            const circuit = element.circuit;
            if (circuit.type !== 'rlc') return false;
            return [circuit.resistance, circuit.inductance, circuit.capacitance].some((field) =>
                field?.expression.trim().startsWith('pcb_')
            );
        });
        return {
            thickness: stackup.some((source) => source.startsWith('pcb_h_')),
            copper: stackup.some((source) => source.startsWith('pcb_t_')),
            dielectric,
            parts
        };
    }

    const finishBoardImport = () =>
        attempt(async () => {
            const file = pickedBoard;
            boardDialog?.close();
            if (!file) return;
            if (file.board) {
                const imported = ok(
                    await api.reimportBoard(store.id, file.board.id, {
                        file_name: file.name,
                        content: file.content,
                        parameters: { ...boardChoice }
                    })
                ).data;
                boardNotes = imported.notes;
                return;
            }
            const name = file.name.replace(/\.kicad_pcb$/, '').replaceAll('/', '_') || 'board';
            const taken = new Set(details.geometry.map((node) => node.name));
            let fresh = name;
            for (let k = 2; taken.has(fresh); k++) fresh = `${name} ${k}`;
            const imported = ok(
                await api.importBoard(store.id, {
                    name: fresh,
                    file_name: file.name,
                    content: file.content,
                    parent,
                    parameters: { ...boardChoice }
                })
            ).data;
            boardNotes = imported.notes;
            await select(store.id, 'geometry', imported.node);
        });

    $effect(() => loadMeshes(details));
    /** What the last mesh import or re-import noted. */
    let meshNotes = $state<string[]>([]);

    const importMesh = () =>
        attempt(async () => {
            const file = await pickMeshFile();
            if (!file) return;
            const name = file.name.replace(/\.stl$/i, '').replaceAll('/', '_') || 'mesh';
            const taken = new Set(details.geometry.map((node) => node.name));
            let fresh = name;
            for (let k = 2; taken.has(fresh); k++) fresh = `${name} ${k}`;
            const imported = ok(
                await api.importMesh(store.id, {
                    name: fresh,
                    file_name: file.name,
                    base64: file.base64,
                    parent
                })
            ).data;
            meshNotes = imported.notes;
            await select(store.id, 'geometry', imported.node);
        });

    const reimportMesh = (mesh: MeshInfo) =>
        attempt(async () => {
            const file = await pickMeshFile();
            if (!file) return;
            const imported = ok(
                await api.reimportMesh(store.id, mesh.id, {
                    file_name: file.name,
                    base64: file.base64
                })
            ).data;
            meshNotes = imported.notes;
        });

    /** Replaces a wire by an object of a tube on its points; the node keeps its id. */
    const makeTube = (wire: WireInfo) =>
        attempt(async () => {
            ok(await api.wireToTube(store.id, wire.id));
        });

    const reimportBoard = (board: BoardInfo) =>
        attempt(async () => {
            const file = await pickBoardFile();
            if (!file) return;
            pickedBoard = { ...file, board, view: await previewOf(file) };
            boardChoice = boardParameters(board);
            boardDialog?.showModal();
        });

    /** Adds a drawn board: a 20 × 10 outline, copper on both sides of a 1.6 core. */
    const drawBoard = () =>
        attempt(async () => {
            const pec = details.materials.find((m) => m.kind.type === 'pec')?.id ?? 1;
            const core =
                details.materials.find((m) => m.kind.type === 'normal' && /fr-?4/i.test(m.name))
                    ?.id ??
                details.materials.find((m) => m.kind.type === 'normal')?.id ??
                0;
            const id = await edits.nodes.create(store, {
                kind: 'board',
                name: freshName('board', children(details, parent)),
                parent,
                outline: { type: 'box', min: { x: '0', y: '0' }, max: { x: '20', y: '10' } },
                children: [
                    { kind: 'board_layer', name: 'F.Cu', material: pec, copper: true },
                    { kind: 'board_layer', name: 'core', material: core, thickness: '1.6' },
                    { kind: 'board_layer', name: 'B.Cu', material: pec, copper: true },
                    { kind: 'board_vias', name: 'vias' },
                    { kind: 'board_parts', name: 'parts' }
                ]
            });
            await select(store.id, 'geometry', id);
        });

    /** The board a board's child is in. */
    function boardOf(node: NodeInfo): BoardInfo {
        let next: NodeInfo | undefined = node;
        while (next && !isBoard(next)) next = nodeOf(details, next.parent);
        return next as BoardInfo;
    }

    let collapsed = $state(new Set<number>());
    /** The element, excitation or output picked in the tree, whose form shows. */
    const load = $derived(selectedLoad());
    /** The loads the tree's filters let through, in a node or at the top. */
    const shownLoadsIn = (node: number) =>
        loadsIn(details, node).filter((entry) => ui.treeShows(entry.section));
    const topLoads = $derived(
        (
            [
                ['elements', details.elements],
                ['excitations', details.excitations],
                ['outputs', details.outputs]
            ] as const
        )
            .filter(([section]) => ui.treeShows(section))
            .flatMap(([section, list]) =>
                list
                    .filter((entry) => entry.parent == null)
                    .map(
                        (entry): Load => ({
                            section,
                            id: entry.id,
                            name: entry.name,
                            tags: entry.tags ?? [],
                            parent: null
                        })
                    )
            )
    );
    /** The nodes that hold a load the filters let through, and what holds them. */
    const holding = $derived.by(() => {
        const found = new Set<number>();
        const lists = [
            ['elements', details.elements],
            ['excitations', details.excitations],
            ['outputs', details.outputs]
        ] as const;
        for (const [section, list] of lists) {
            if (!ui.treeShows(section)) continue;
            for (const entry of list) {
                if (typeof entry.parent !== 'number') continue;
                found.add(entry.parent);
                for (const holder of ancestors(details, entry.parent)) found.add(holder.id);
            }
        }
        return found;
    });
    /**
     * Which nodes are folded: as the user left them, or with the geometry
     * filtered out, none that holds a shown load.
     */
    const folded = $derived.by(() => {
        if (ui.treeShows('geometry')) return collapsed;
        const open = new Set(collapsed);
        for (const node of details.geometry) {
            if (!holding.has(node.id)) continue;
            if (isCollapsed(open, node)) {
                if (open.has(node.id)) open.delete(node.id);
                else open.add(node.id);
            }
        }
        return open;
    });
    /**
     * The tree's rows: every node, or with the geometry filtered out, only
     * those that hold a shown load, so the loads keep their place.
     */
    const rows = $derived.by(() => {
        const all = treeRows(details, folded);
        return ui.treeShows('geometry') ? all : all.filter((row) => holding.has(row.item.id));
    });
    /**
     * The loads listed after each row: a node's after its last row inside
     * it, so they follow its child nodes, the innermost node's first.
     */
    const loadsAfter = $derived.by(() => {
        const after = new Map<number, (Load & { depth: number })[]>();
        const ends: { end: number; depth: number; loads: Load[] }[] = [];
        rows.forEach((row, index) => {
            const open =
                row.kind === 'object' ||
                isBoardLeaf(row.item, details) ||
                !isCollapsed(folded, row.item);
            const loads = open ? shownLoadsIn(row.item.id) : [];
            if (!loads.length) return;
            let end = index;
            while (end + 1 < rows.length && rows[end + 1].depth > row.depth) end++;
            ends.push({ end, depth: row.depth, loads });
        });
        ends.sort((a, b) => a.end - b.end || b.depth - a.depth);
        for (const { end, depth, loads } of ends) {
            const list = after.get(end) ?? [];
            list.push(...loads.map((entry) => ({ ...entry, depth: depth + 1 })));
            after.set(end, list);
        }
        return after;
    });
    const loadIcons = {
        elements: elementIcon,
        excitations: excitationIcon,
        outputs: outputIcon
    };
    const filters: { key: keyof TreeFilters; label: string; icon: typeof elementIcon }[] = [
        { key: 'geometry', label: 'Geometry', icon: shapes },
        { key: 'elements', label: 'Elements', icon: elementIcon },
        { key: 'excitations', label: 'Excitations', icon: excitationIcon },
        { key: 'outputs', label: 'Outputs', icon: outputIcon }
    ];
    const loadLists = $derived({
        elements: details.elements,
        excitations: details.excitations,
        outputs: details.outputs
    });

    /** Deletes the selected load, as its own section did. */
    const removeLoad = (target: { section: LoadSection; id: number }) =>
        attempt(async () => {
            await edits[target.section].remove(store, target.id);
            await select(store.id, 'geometry', null);
        });
    const loadLabels = { elements: 'element', excitations: 'excitation', outputs: 'output' };
    let error = $state<string | null>(null);

    /** Where new entries go: into the selected group or boolean, or beside the selected object. */
    /** Where new nodes go: in the selected holder, or beside the selection; beside a sweep, which holds only its sheet. */
    const parent = $derived.by(() => {
        const base = group ? group.id : ((object ?? conductor)?.parent ?? null);
        const holder = holders.find((entry) => entry.id === base);
        return holder && isSweep(holder) ? (holder.parent ?? null) : base;
    });

    /** Nodes picked with Ctrl or Shift, to combine; the selected one first. */
    let picked = $state<number[]>([]);
    const selectedNodeId = $derived(
        object?.id ?? conductor?.id ?? meshNode?.id ?? group?.id ?? null
    );
    const combining = $derived(
        selectedNodeId == null
            ? picked
            : [selectedNodeId, ...picked.filter((id) => id !== selectedNodeId)]
    );

    async function attempt(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const addObject = () =>
        attempt(async () =>
            select(store.id, 'geometry', await appendObject(store, details, parent))
        );
    const addConductor = (kind: 'sheet' | 'polygon' | 'wire') =>
        attempt(async () =>
            select(store.id, 'geometry', await appendConductor(store, details, parent, kind))
        );
    const addGroup = () =>
        attempt(async () => selectGroup(store.id, await appendGroup(store, details, parent)));
    const combineInto = (operation: Operation) =>
        attempt(async () => {
            const id = await combine(store, details, combining, operation);
            clearPicks();
            if (id != null) await selectGroup(store.id, id);
        });

    const sweepInto = (
        sheet: Extract<ConductorInfo, { kind: 'sheet' }>,
        kind: 'extrude' | 'revolve'
    ) =>
        attempt(async () => {
            const id = await sweepSheet(store, details, sheet, kind);
            await selectGroup(store.id, id);
        });

    const lofting = $derived(space ? loftable(details, combining) : null);
    const loftInto = () =>
        attempt(async () => {
            const id = await loftSheets(store, details, combining);
            clearPicks();
            if (id != null) await selectGroup(store.id, id);
        });

    const wrapInto = (kind: 'offset' | 'shell') =>
        attempt(async () => {
            const id = await wrapIn(store, details, combining[0], kind);
            clearPicks();
            if (id != null) await selectGroup(store.id, id);
        });

    const copyInto = (kind: CopyKind) =>
        attempt(async () => {
            const id = await wrapInCopies(store, details, combining, kind);
            clearPicks();
            if (id != null) await selectGroup(store.id, id);
        });

    const patch = (id: number, fields: NodePatch) => edits.nodes.update(store, id, fields);

    const removeObject = (target: ObjectInfo | ConductorInfo | MeshInfo) =>
        attempt(async () => {
            if (await deleteObject(store, target)) await select(store.id, 'geometry', null);
        });
    const removeGroup = (target: HolderInfo) =>
        attempt(async () => {
            if (await deleteGroup(store, target)) await select(store.id, 'geometry', null);
        });

    /** Delete or Backspace deletes the selected node, in any view; Undo brings it back. */
    /** Delete deletes the selection; Escape clears it and the picked nodes. */
    function deleteKey(event: KeyboardEvent) {
        if (!['Delete', 'Backspace', 'Escape'].includes(event.key)) return;
        if (event.defaultPrevented || event.ctrlKey || event.altKey || event.metaKey) return;
        const editing =
            event.target instanceof Element &&
            event.target.closest(
                'input, textarea, select, [contenteditable], [role="dialog"], dialog'
            );
        if (editing) return;
        if (event.key === 'Escape') {
            if (picked.length || object || conductor || meshNode || group || load) {
                event.preventDefault();
                clearPicks();
                select(store.id, 'geometry', null);
            }
            return;
        }
        const target = object ?? conductor ?? meshNode;
        if (load) {
            event.preventDefault();
            removeLoad(load);
        } else if (target) {
            event.preventDefault();
            removeObject(target);
        } else if (group) {
            event.preventDefault();
            removeGroup(group);
        }
    }

    /** A sheet's profile on the plane across `axis`, its box's values kept in order. */
    function reaxis(sheet: Extract<ConductorInfo, { kind: 'sheet' }>, axis: Axis): ShapeString {
        const shape = sheet.profile;
        const [u, v] = profileAxes[sheet.axis];
        const [nu, nv] = profileAxes[axis];
        // 3D: any profile keeps its shape, its plane's axes renamed.
        if (space)
            return renameAxes(
                renameAxes(shapeSource(shape), intoXZ([u, v])),
                inverse(intoXZ([nu, nv]))
            );
        if (shape.type !== 'box') return { type: 'box', min: {}, max: {} };
        if (!space) {
            // 2D: the segment runs along the plane's other axis.
            const from: Axis = sheet.axis === 'x' ? 'z' : 'x';
            const to: Axis = axis === 'x' ? 'z' : 'x';
            const end = (point: typeof shape.min) => ({ [to]: point[from]?.expression ?? '0' });
            return { type: 'box', min: end(shape.min), max: end(shape.max) };
        }
        const plane = (point: typeof shape.min) => ({
            [nu]: point[u]?.expression ?? '0',
            [nv]: point[v]?.expression ?? '0'
        });
        return { type: 'box', min: plane(shape.min), max: plane(shape.max) };
    }

    /** A box profile with one end's coordinate set. */
    function profileWith(
        sheet: Extract<ConductorInfo, { kind: 'sheet' }>,
        corner: 'min' | 'max',
        axis: Axis,
        expression: string
    ): ShapeString {
        const source = (shape: typeof sheet.profile) => {
            if (shape.type !== 'box') return null;
            const point = (p: typeof shape.min) =>
                Object.fromEntries(
                    (['x', 'y', 'z'] as const).filter((a) => p[a]).map((a) => [a, p[a]!.expression])
                );
            return { min: point(shape.min), max: point(shape.max) };
        };
        const box = source(sheet.profile) ?? { min: {}, max: {} };
        box[corner] = { ...box[corner], [axis]: expression };
        return { type: 'box', ...box };
    }

    type WireInfo = Extract<ConductorInfo, { kind: 'wire' }>;

    /** A wire's path as sources, with one point's coordinate set, or a point added or taken. */
    function pathOf(wire: WireInfo): VertexString[] {
        return wire.path.map(vertexSource);
    }

    /** An optional field left out: empty, with nothing to show. */
    const absent: ExprInfo = { expression: '', value: { kind: 'unevaluated' } };

    /** The wire point whose stretch range is open, as `wire id:index`. */
    let openWirePoint = $state<string | null>(null);

    /**
     * Makes point `k` of a straight wire a stretch, a straight run in `$u`
     * from it to the next point to start from, or a plain point again at
     * where it starts.
     */
    function toggleWireStretch(wire: WireInfo, k: number) {
        const path = pathOf(wire);
        const value = (info: ExprInfo | null | undefined) =>
            info?.value.kind === 'value' ? info.value.value : null;
        const starts = entryStarts(wire.path, wire.sampled_path);
        const at = (j: number) => {
            const point = starts[j];
            if (!point) return null;
            const xyz = [value(point.x), value(point.y), value(point.z)];
            return xyz.every((v) => v != null) ? (xyz as number[]) : null;
        };
        const a = at(k);
        // The last point runs on as far again as from the one before.
        const before = at(k - 1);
        const b =
            k + 1 < starts.length
                ? at(k + 1)
                : a && before
                  ? a.map((v, i) => 2 * v - before[i])
                  : null;
        const point = path[k];
        if (point.u) {
            const plain: VertexString = { ...point, u: undefined };
            path[k] = a ? { ...plain, x: String(a[0]), y: String(a[1]), z: String(a[2]) } : plain;
        } else {
            if (!a || !b) return Promise.resolve();
            path[k] = {
                x: linearInU(a[0], b[0]),
                y: linearInU(a[1], b[1]),
                z: linearInU(a[2], b[2]),
                u: { segments: 32 }
            };
        }
        return patch(wire.id, { path });
    }

    function toggle(id: number) {
        const next = new Set(collapsed);
        if (!next.delete(id)) next.add(id);
        collapsed = next;
    }

    // What is picked in a view, the tree unfolds to and scrolls to.
    let revealed: string | null = null;
    $effect(() => {
        const key = load ? `${load.section}/${load.id}` : `${selectedGroup()}/${selectedId()}`;
        if (key === revealed) return;
        revealed = key;
        const lists = {
            elements: details.elements,
            excitations: details.excitations,
            outputs: details.outputs
        };
        const parent = load
            ? lists[load.section].find((entry) => entry.id === load.id)?.parent
            : nodeOf(details, selectedGroup() ?? selectedId())?.parent;
        if (typeof parent !== 'number') return;
        untrack(() => {
            const next = unfoldedTo(details, collapsed, parent);
            if (next.size !== collapsed.size || [...next].some((id) => !collapsed.has(id)))
                collapsed = next;
        });
        tick().then(() =>
            document
                .querySelector('[role="listbox"][aria-label="Geometry"] [aria-selected="true"]')
                ?.scrollIntoView({ block: 'nearest' })
        );
    });

    /** The details with stretches sampled, for sizes. */
    const sampled = $derived(drawn(details));

    function bounds(target: ObjectInfo): string {
        const shown = (sampled.geometry.find((node) => node.id === target.id) ??
            target) as ObjectInfo;
        if (flat) return shapeSummary(sampled, shown, unit);
        if (space) return solidSummary(sampled, shown, unit);
        const span = objectSpans(details).find((entry) => entry.id === target.id);
        if (!span) return target.enabled ? 'invalid bounds' : 'off';
        return `${formatNumber(span.start)} … ${formatNumber(span.end)} ${unit}`;
    }

    /** Whether a row is a node that holds others. */
    const holds = (row: Row) => row.kind !== 'object' && row.kind !== 'leaf';

    /** The row a Shift-click picks from: the last one clicked without Shift. */
    let anchor = $state<string | null>(null);
    /** Elements, excitations and outputs picked besides the selection, as `elements/3`. */
    let pickedLoads = $state<string[]>([]);
    const nodeKey = (id: number) => `node/${id}`;
    const loadKey = (entry: { section: LoadSection; id: number }) => `${entry.section}/${entry.id}`;
    const selectedKey = $derived(
        selectedNodeId != null ? nodeKey(selectedNodeId) : load ? loadKey(load) : null
    );
    /** The selected load and those picked with it. */
    const loadPicks = $derived(
        load ? [loadKey(load), ...pickedLoads.filter((key) => key !== loadKey(load))] : pickedLoads
    );
    const selectionCount = $derived(combining.length + loadPicks.length);
    /** Every row of the tree, nodes and loads, in the order they show. */
    const order = $derived([
        ...rows.flatMap((row, index) => [
            nodeKey(row.item.id),
            ...(loadsAfter.get(index) ?? []).map(loadKey)
        ]),
        ...topLoads.map(loadKey)
    ]);

    function clearPicks() {
        picked = [];
        pickedLoads = [];
    }

    /** Picks rows by key, besides the selection. */
    function setPicks(keys: string[]) {
        const rest = keys.filter((key) => key !== selectedKey);
        picked = rest.filter((key) => key.startsWith('node/')).map((key) => Number(key.slice(5)));
        pickedLoads = rest.filter((key) => !key.startsWith('node/'));
    }

    /**
     * A click on a row: selects it (`open`); with Ctrl it picks it too, or
     * drops it; with Shift it picks every row from the last clicked to it.
     */
    function pick(event: MouseEvent, key: string, open: () => void) {
        if (event.shiftKey) {
            const from = order.indexOf(anchor ?? selectedKey ?? '');
            const to = order.indexOf(key);
            if (from >= 0 && to >= 0) {
                setPicks(order.slice(Math.min(from, to), Math.max(from, to) + 1));
                return;
            }
        }
        anchor = key;
        if (event.ctrlKey || event.metaKey || event.shiftKey) {
            if (selectedKey == null) return open();
            const keys = [...picked.map(nodeKey), ...pickedLoads];
            setPicks(keys.includes(key) ? keys.filter((entry) => entry !== key) : [...keys, key]);
            return;
        }
        clearPicks();
        open();
    }

    function choose(event: MouseEvent, row: Row) {
        const id = row.item.id;
        pick(event, nodeKey(id), () =>
            holds(row) ? selectGroup(store.id, id) : select(store.id, 'geometry', id)
        );
    }

    /** The picked loads as entries. */
    const pickedEntries = () =>
        loadPicks.map((key) => {
            const [section, id] = key.split('/');
            return { section: section as LoadSection, id: Number(id) };
        });
    const loadEnabled = (entry: { section: LoadSection; id: number }) =>
        loadLists[entry.section].find((item) => item.id === entry.id)?.enabled !== false;

    /** Hides or shows the selection in the views. */
    function hideSelection(hidden: boolean) {
        ui.setHidden(store.id, combining, hidden);
        ui.setHiddenDevices(store.id, loadPicks, hidden);
    }
    /** Enables or disables the selection, as one step to undo. */
    const enableSelection = (enabled: boolean) =>
        attempt(() =>
            grouped(store.id, `${enabled ? 'enable' : 'disable'} ${selectionCount}`, async () => {
                if (combining.length) await setNodesEnabled(store, combining, enabled);
                for (const entry of pickedEntries())
                    await edits[entry.section].update(store, entry.id, { enabled });
            })
        );
    /** Deletes the selection and what it holds, as one step to undo. */
    const deleteSelection = () =>
        attempt(async () => {
            const removable = combining.filter((id) => {
                const node = nodeOf(details, id);
                return node != null && !isOfBoard(node);
            });
            const entries = pickedEntries();
            const count = removable.length + entries.length;
            if (!count) return;
            if (!confirm(`Delete ${count} entries and what they hold?`)) return;
            await grouped(store.id, `delete ${count}`, async () => {
                if (removable.length) await removeNodes(store, removable);
                // Those in a deleted node went with it.
                for (const entry of entries) {
                    const lists = store.details!;
                    if (lists[entry.section].some((item) => item.id === entry.id))
                        await edits[entry.section].remove(store, entry.id);
                }
            });
            clearPicks();
            await select(store.id, 'geometry', null);
        });

    // ---- Order: the last in the list is in front, where objects overlap.

    /** Moves a node into `parent` at `index` among the others there; none puts it last. */
    function move(id: number, parentId: number | null, index: number | null) {
        // Always an index: without one the editor moves only a node that changes parent.
        const fields = { parent: parentId, index: index ?? children(details, parentId).length };
        return attempt(() => patch(id, fields));
    }

    /** One step up or down among its siblings. */
    function step(id: number, by: -1 | 1) {
        const info = details.geometry.find((entry) => entry.id === id);
        if (!info) return;
        const siblings = children(details, info.parent ?? null);
        const index = info.index + by;
        if (index < 0 || index >= siblings.length) return;
        return move(id, info.parent ?? null, index);
    }

    /** Where a dragged row would go: before or after a row, or into a group or boolean. */
    /** `end`: last at the top, from the empty space below the rows; `row` is the last row. */
    type Drop = { row: Row; place: 'before' | 'after' | 'into' | 'end' };
    let dragged = $state<number | null>(null);
    /** Whether a row is being dragged: the dragged entry, or inside a dragged node. */
    function isDragged(row: Row) {
        if (dragged == null) return false;
        return row.item.id === dragged || isInside(details, row.item.parent, dragged);
    }

    /** Below an open group's own row, which comes right before its first entry. */
    const opensInto = (target: Drop) =>
        target.place === 'after' &&
        holds(target.row) &&
        !isCollapsed(collapsed, target.row.item) &&
        children(details, target.row.item.id).length > 0;

    // Raw: a deep proxy of the row would never equal the row itself.
    let drop = $state.raw<Drop | null>(null);
    /** An element, excitation or output being dragged onto the node it goes in. */
    let draggedLoad = $state<Load | null>(null);

    /** Puts a load in a node, or in none: its points stay as written, now in the node's frame. */
    const moveLoad = (entry: Load, parent: number | null) =>
        attempt(() => edits[entry.section].update(store, entry.id, { parent }));

    function dragOver(event: DragEvent, row: Row) {
        if (draggedLoad) {
            event.preventDefault();
            drop = { row, place: 'into' };
            return;
        }
        if (dragged == null || row.item.id === dragged) return;
        // Nothing goes into itself or a node inside it: no row inside it takes it.
        const beside = row.item.parent ?? null;
        if (beside != null && isInside(details, beside, dragged)) return;
        event.preventDefault();
        const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
        const at = (event.clientY - box.top) / box.height;
        const place = holds(row) && at > 0.25 && at < 0.75 ? 'into' : at < 0.5 ? 'before' : 'after';
        drop = { row, place };
    }

    /** Below the last row: the entry goes last at the top. */
    function listDragOver(event: DragEvent & { currentTarget: HTMLElement }) {
        if ((dragged == null && !draggedLoad) || event.target !== event.currentTarget) return;
        const last = event.currentTarget.lastElementChild;
        const row = rows.at(-1);
        if (draggedLoad && last && event.clientY >= last.getBoundingClientRect().bottom) {
            event.preventDefault();
            if (row) drop = { row, place: 'end' };
            return;
        }
        if (!row || !last || event.clientY < last.getBoundingClientRect().bottom) return;
        event.preventDefault();
        drop = { row, place: 'end' };
    }

    function dropOn(event: DragEvent) {
        event.preventDefault();
        if (draggedLoad) {
            const [entry, target] = [draggedLoad, drop];
            draggedLoad = null;
            drop = null;
            if (target?.place === 'into') return moveLoad(entry, target.row.item.id);
            if (target?.place === 'end' || !target) return moveLoad(entry, null);
            return;
        }
        const [id, target] = [dragged, drop];
        dragged = null;
        drop = null;
        if (id == null || !target) return;
        if (target.place === 'end') return move(id, null, null);
        if (target.place === 'into') return move(id, target.row.item.id, null);
        if (opensInto(target)) return move(id, target.row.item.id, 0);
        const parentId = target.row.item.parent ?? null;
        const others = children(details, parentId).filter((child) => child.id !== id);
        const at = others.findIndex((child) => child.id === target.row.item.id);
        return move(id, parentId, at + (target.place === 'after' ? 1 : 0));
    }

    function keydown(event: KeyboardEvent) {
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
        event.preventDefault();
        if (event.altKey) {
            if (selectedNodeId != null) step(selectedNodeId, event.key === 'ArrowUp' ? -1 : 1);
            return;
        }
        const index = rows.findIndex((row) => row.item.id === selectedNodeId);
        const next = rows[index + (event.key === 'ArrowDown' ? 1 : -1)];
        if (!next) return;
        if (holds(next)) selectGroup(store.id, next.item.id);
        else select(store.id, 'geometry', next.item.id);
    }
</script>

{#snippet boardLayerRow(layerNode: BoardLayerInfo, layer: LayerView)}
    <div class="border-line grid gap-1.5 border-b pb-2 text-sm">
        <label class="flex items-center gap-2">
            <input
                type="checkbox"
                checked={layerNode.enabled}
                onchange={(event) =>
                    attempt(() => patch(layerNode.id, { enabled: event.currentTarget.checked }))} />
            <span class:text-muted={!layerNode.enabled}>{layer.name}</span>
            <span
                class="text-muted ml-auto text-xs tabular-nums"
                title="Height in the board, {unit}">
                {layer.copper
                    ? `at ${formatNumber(layer.top)}`
                    : `${formatNumber(layer.bottom)} – ${formatNumber(layer.top)}`}
                {unit}
            </span>
        </label>
        {#if layerNode.enabled}
            <div class="grid grid-cols-2 gap-2 pl-6">
                {#if layerNode.thickness}
                    <ExprInput
                        label="Thickness"
                        {unit}
                        info={layerNode.thickness}
                        commit={(thickness) => patch(layerNode.id, { thickness })} />
                {:else}
                    <span
                        class="text-muted self-end pb-1.5 text-xs"
                        title="Re-import to make it a parameter">
                        Thickness from the file
                    </span>
                {/if}
                <label class="flex min-w-0 flex-col gap-1">
                    <span class="label">{layer.copper ? 'Copper' : 'Material'}</span>
                    <select
                        class="control"
                        value={layerNode.material}
                        onchange={(event) =>
                            attempt(() =>
                                patch(layerNode.id, {
                                    material: Number(event.currentTarget.value)
                                })
                            )}>
                        {#each layer.copper ? conductors : details.materials as material (material.id)}
                            <option value={material.id}>{material.name}</option>
                        {/each}
                    </select>
                </label>
            </div>
        {/if}
    </div>
{/snippet}

{#snippet wrapFields(target: WrapInfo)}
    {@const count = details.geometry.filter((node) => node.parent === target.id).length}
    {@const faces = target.kind === 'shell' ? openFaces(details, target) : []}
    {@const problems = surfaceProblems(details, target)}
    <section class="grid gap-3">
        {#if count !== 1}
            <p class="text-warning text-xs">
                {count
                    ? `It has ${count} children; it takes one: put them in a group or a boolean.`
                    : 'Put one node in it: drag it onto it in the list.'}
            </p>
        {/if}
        {#if target.kind === 'offset'}
            <div class="grid grid-cols-3 gap-3">
                <ExprInput
                    label="Distance"
                    {unit}
                    info={target.distance}
                    commit={(distance) => patch(target.id, { distance })}>
                    {#snippet help()}
                        <p>
                            How far it grows its child, rounding convex edges; a negative distance
                            shrinks it.
                        </p>
                    {/snippet}
                </ExprInput>
            </div>
        {:else}
            <div class="grid grid-cols-3 gap-3">
                <ExprInput
                    label="Thickness"
                    {unit}
                    info={target.thickness}
                    commit={(thickness) => patch(target.id, { thickness })}>
                    {#snippet help()}
                        <p>The wall's thickness, along the child's surface.</p>
                    {/snippet}
                </ExprInput>
                <label class="flex min-w-0 flex-col gap-1">
                    <span class="label truncate">Side</span>
                    <select
                        class="control"
                        value={target.side}
                        onchange={(event) =>
                            attempt(() =>
                                patch(target.id, {
                                    side: event.currentTarget.value as ShellSide
                                })
                            )}>
                        <option value="in">Inside: outer sizes stay</option>
                        <option value="out">Outside: inner sizes stay</option>
                        <option value="centered">Centered</option>
                    </select>
                </label>
            </div>
            {#if faces.length}
                <div class="flex flex-wrap items-center gap-3 text-xs">
                    <span class="label">Open</span>
                    {#each faces as face (face)}
                        <label class="flex items-center gap-1">
                            <input
                                type="checkbox"
                                checked={(target.open ?? []).includes(face)}
                                onchange={(event) => {
                                    const open = (target.open ?? []).filter((f) => f !== face);
                                    if (event.currentTarget.checked) open.push(face);
                                    attempt(() => patch(target.id, { open }));
                                }} />
                            <code>{face}</code>
                        </label>
                    {/each}
                </div>
            {/if}
        {/if}
        {#each problems as problem (problem)}
            <p class="text-warning text-xs">{problem}</p>
        {/each}
    </section>
{/snippet}

{#snippet sweepFields(target: SweepInfo)}
    {@const sheet = sweptSheet(details, target)}
    <section class="grid gap-3">
        {#if !sheet}
            <p class="text-warning text-xs">
                Put one sheet in it, its profile: drag a sheet onto it in the list.
            </p>
        {/if}
        {#if target.kind === 'extrude'}
            <div class="grid grid-cols-3 gap-3">
                <ExprInput
                    label="Height"
                    {unit}
                    info={target.height}
                    commit={(height) => patch(target.id, { height })}>
                    {#snippet help()}
                        <p>How far it rises from its sheet, along the sheet's axis.</p>
                    {/snippet}
                </ExprInput>
                <OptionalExpr
                    label="Taper"
                    unit="°"
                    info={target.taper}
                    fallback="0"
                    initial="10"
                    clearLabel="No taper"
                    commit={(taper) => patch(target.id, { taper: taper ?? null })}>
                    {#snippet help()}
                        <p>
                            A taper leans the sides in by its angle as it rises; a negative one
                            leans them out.
                        </p>
                    {/snippet}
                </OptionalExpr>
            </div>
        {:else}
            {@const own = sheet
                ? (['x', 'y', 'z'] as Axis[]).find((a) => a !== target.axis && a !== sheet.axis)
                : undefined}
            <div class="grid grid-cols-3 gap-3">
                <label class="flex min-w-0 flex-col gap-1">
                    <span class="label truncate">About</span>
                    <select
                        class="control"
                        value={target.axis}
                        onchange={(event) =>
                            attempt(() =>
                                patch(target.id, { axis: event.currentTarget.value as Axis })
                            )}>
                        {#each ['x', 'y', 'z'] as Axis[] as axis (axis)}
                            <option value={axis} disabled={axis === sheet?.axis}>{axis}</option>
                        {/each}
                    </select>
                </label>
                {#if own}
                    <ExprInput
                        label="Through {own}"
                        {unit}
                        info={target.origin?.[own] ?? undefined}
                        commit={(value) =>
                            patch(target.id, {
                                origin: { ...toSource(target.origin ?? {}), [own]: value }
                            })}>
                        {#snippet help()}
                            <p>
                                It turns about the line along {target.axis} in the sheet's plane, at
                                this {own}.
                            </p>
                        {/snippet}
                    </ExprInput>
                {/if}
            </div>
            <div class="grid grid-cols-3 gap-3">
                <OptionalExpr
                    label="Start angle"
                    unit="°"
                    info={target.start_angle}
                    fallback="0"
                    initial="0"
                    clearLabel="Full turn"
                    commit={(angle) =>
                        patch(target.id, {
                            start_angle: angle ?? null,
                            ...(angle != null && !target.end_angle ? { end_angle: '180' } : {}),
                            ...(angle == null ? { end_angle: null } : {})
                        })}>
                    {#snippet help()}
                        <p>
                            Angles count from the sheet, a positive one turning it towards its own
                            axis ({sheet?.axis ?? 'its axis'}).
                        </p>
                    {/snippet}
                </OptionalExpr>
                <OptionalExpr
                    label="End angle"
                    unit="°"
                    info={target.end_angle}
                    fallback="360"
                    initial="180"
                    clearLabel="Full turn"
                    commit={(angle) =>
                        patch(target.id, {
                            end_angle: angle ?? null,
                            ...(angle != null && !target.start_angle ? { start_angle: '0' } : {}),
                            ...(angle == null ? { start_angle: null } : {})
                        })} />
            </div>
        {/if}
    </section>
{/snippet}

{#snippet loftFields(target: LoftInfo)}
    {@const inside = details.geometry.filter((node) => node.parent === target.id)}
    {@const sheet = inside
        .flatMap((node) =>
            node.kind === 'sheet'
                ? [node]
                : details.geometry.filter((inner) => inner.parent === node.id)
        )
        .find((node) => node.kind === 'sheet')}
    {@const plane = sheet?.kind === 'sheet' ? profileAxes[sheet.axis] : null}
    <section class="grid gap-3">
        {#if !sheet}
            <p class="text-warning text-xs">
                Put two sheets in it at least, its profiles: drag sheets onto it in the list.
            </p>
        {/if}
        <div class="grid grid-cols-3 gap-3">
            <OptionalExpr
                label="Twist"
                unit="°"
                info={target.twist}
                fallback="0"
                initial="90"
                clearLabel="No twist"
                commit={(twist) => patch(target.id, { twist: twist ?? null })}>
                {#snippet help()}
                    <p>
                        How far the profiles turn from the first sheet to the last, evenly, about
                        the line along the axis through the origin.
                    </p>
                {/snippet}
            </OptionalExpr>
            {#if plane && target.twist}
                {#each plane as axis (axis)}
                    <ExprInput
                        label="Origin {axis}"
                        {unit}
                        info={target.origin?.[axis] ?? undefined}
                        commit={(value) =>
                            patch(target.id, {
                                origin: { ...toSource(target.origin ?? {}), [axis]: value }
                            })}>
                        {#snippet help()}
                            <p>Where the line the twist turns about crosses the profiles' plane.</p>
                        {/snippet}
                    </ExprInput>
                {/each}
            {/if}
        </div>
    </section>
{/snippet}

{#snippet boxInfo(id: number)}
    {@const box = nodeBox(details, id)}
    {@const open = ui.cardOpen('bounds', true)}
    {#if box}
        <section class="grid gap-2">
            <div class="flex items-center gap-2">
                <button
                    type="button"
                    class="flex items-center gap-2 text-left"
                    aria-expanded={open}
                    onclick={() => ui.setCardOpen('bounds', !open)}>
                    <span class="font-semibold">{open ? '▾' : '▸'} Bounding box</span>
                    {#if !open}
                        <span class="text-muted text-xs tabular-nums">
                            {box.axes
                                .map((_, i) => formatNumber(box.max[i] - box.min[i]))
                                .join(' × ')}
                            {unit}
                        </span>
                    {/if}
                </button>
                <Help title="Bounding box">
                    <p>
                        Where the model puts it{group
                            ? ', around every enabled solid or shape it holds'
                            : ''}; copies are not in it.
                    </p>
                </Help>
            </div>
            {#if open}
                <table class="w-fit text-xs tabular-nums">
                    <thead>
                        <tr class="text-muted text-left">
                            <th class="pr-6 font-normal">Axis</th>
                            <th class="pr-6 text-right font-normal">Min, {unit}</th>
                            <th class="pr-6 text-right font-normal">Max, {unit}</th>
                            <th class="text-right font-normal">Size, {unit}</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each box.axes as axis, i (axis)}
                            <tr class="border-line border-t">
                                <td class="py-1 pr-6">{axis}</td>
                                <td class="py-1 pr-6 text-right">{formatNumber(box.min[i])}</td>
                                <td class="py-1 pr-6 text-right">{formatNumber(box.max[i])}</td>
                                <td class="py-1 text-right">
                                    {formatNumber(box.max[i] - box.min[i])}
                                </td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </section>
    {/if}
{/snippet}

{#snippet kindHelp(kind: NodeInfo['kind'])}
    {#if kind === 'object'}
        <ul>
            {#if flat || space}
                <!-- prettier-ignore -->
                <li>
                    Values must be constant, but for copy indices (
                    <code>$i</code>,
                    <code>$j</code>,
                    <code>$k</code>,
                    <code>$n</code>) in copy nodes.
                </li>
            {:else}
                <li>Bounds must be constant.</li>
            {/if}
            <li>
                Where {noun}s overlap, the one later in the list wins: drag rows to reorder them, or
                use Alt+↑/↓.
            </li>
            <li>A disabled {noun} stays in the project but not in the model or the view.</li>
        </ul>
    {:else if kind === 'sheet'}
        <p>A sheet conducts on the plane across its axis, with no thickness on the grid.</p>
        <p>Of perfect conductor, or of lossy metal thicker than its skin depth, it is opaque.</p>
    {:else if kind === 'board'}
        <p>The board sits as KiCad draws it seen from above, with its bottom copper at z = 0.</p>
        <p>
            Its copper is sheets, its dielectric layers the outline extruded through them, its
            plated holes rods of copper.
        </p>
        <p>
            It holds a node per layer, each copper layer a node per net, its vias by net and its
            parts. Disable one to leave it out; hide one to see past it.
        </p>
        <p>The project keeps the file; re-import keeps what is set on its nodes.</p>
    {:else if kind === 'board_layer'}
        <p>
            A layer of the board's stackup: its copper's or its dielectric's material, its
            thickness.
        </p>
        <p>Disabled, it and its nets leave the model.</p>
    {:else if kind === 'board_net'}
        <p>
            The copper of one net on a layer, or its plated holes in the vias. It carries the tag
            <code>net:</code>
            and the net's name, as every node of that net does.
        </p>
    {:else if kind === 'board_vias'}
        <p>The board's plated holes, rods of copper between their layers, by net.</p>
        <p>Hidden, they stay in the model; disabled, they leave it.</p>
    {:else if kind === 'board_parts' || kind === 'board_part'}
        <p>
            The board's footprints, by reference. A two-pad resistor, inductor or capacitor has its
            lumped element on its part; disabling the part takes it out.
        </p>
    {:else if kind === 'wire'}
        <p>
            A thin wire runs along x, then y, then z from each point to the next, on the mesh lines,
            which it puts through its points.
        </p>
        <ul>
            <li>It needs constant values.</li>
            <!-- prettier-ignore -->
            <li>
                A port or element anchors to its <code>start</code>,
                <code>end</code>,
                <code>middle</code>
                or
                <code>points[k]</code>.
            </li>
            <li>Lossy wires run as perfect conductors for now.</li>
        </ul>
    {:else if kind === 'mesh'}
        <p>The solid the triangles of an STL file bound, filled with its material.</p>
        <ul>
            <li>Its triangles must close: a mesh with holes fills nothing.</li>
            <li>The project keeps its triangles; re-import keeps what is set here.</li>
        </ul>
    {:else if kind === 'extrude'}
        <p>An extrude fills the solid its sheet sweeps along the sheet's axis, by its height.</p>
        <ul>
            <li>Its one child is that sheet, its profile, which takes no material of its own.</li>
            <li>A taper leans the sides in by its angle; a negative one leans them out.</li>
            <li>Its transform moves it all.</li>
        </ul>
    {:else if kind === 'revolve'}
        <p>A revolve fills the solid its sheet sweeps turning about a line in the sheet's plane.</p>
        <ul>
            <li>Its one child is that sheet, its profile, which takes no material of its own.</li>
            <li>
                Angles count from the sheet, turning it towards its own axis; without them it turns
                all the way round.
            </li>
            <li>Its transform moves it all.</li>
        </ul>
    {:else if kind === 'loft'}
        <p>A loft fills the solid ruled between its sheets, which lie across one axis.</p>
        <ul>
            <li>
                Its children are those sheets, its profiles, in the order they rise; a copy node of
                one counts as its copies, which may only move along the axis.
            </li>
            <li>
                Their points match one to one as written: each sheet needs as many edges and holes,
                and a circle counts as four quarters from its lower left.
            </li>
            <li>Boxes without bevels, circles and polygons can be profiles.</li>
            <li>A twist turns the profiles evenly about a line along the axis.</li>
            <li>Its transform moves it all; the server draws its surface.</li>
        </ul>
    {:else if kind === 'offset'}
        <p>
            An offset fills its one child grown by its distance, or shrunk when the distance is
            negative.
        </p>
        <ul>
            <li>Growing rounds convex edges and corners, as an etch or a plating does.</li>
            <li>
                It grows through unions and shrinks through intersections and subtracts, of shapes
                without bevels; anything else is an issue, not a guess.
            </li>
            <li>Its child takes no material; the server draws its surface.</li>
        </ul>
    {:else if kind === 'shell'}
        <p>A shell fills a wall of its thickness along its one child's surface.</p>
        <ul>
            <li>
                Inside keeps the child's outer sizes, outside its inner sizes; centered goes half
                each way.
            </li>
            <li>Open faces have no wall: it stops flush with them, and the hole goes through.</li>
            <li>Its child takes no material; the server draws its surface.</li>
        </ul>
    {:else if kind === 'boolean'}
        <p>
            A boolean fills what its children make with its material: their union, their overlap, or
            the first with the others cut out of it.
        </p>
        <ul>
            <li>
                Its children are its operands, in the list's order, and take no material of their
                own; a group among them counts as everything in it.
            </li>
            <li>Drag nodes into it to add them.</li>
            <li>Its transform moves it all.</li>
        </ul>
    {:else if kind === 'group'}
        <ul>
            <li>A group's transform moves everything in it, after their own transforms.</li>
            <li>A disabled group takes what is in it out of the model.</li>
            <li>New objects and groups go into the selected group.</li>
        </ul>
    {:else}
        {#if kind === 'mirror'}
            <p>
                Its contents and their image across the plane through the origin, normal to the
                axis.
            </p>
        {:else if kind === 'polar'}
            <p>
                Its contents turned by 360° / count about the axis through the origin, as a rotation
                turns them.
            </p>
        {:else}
            <p>
                Its contents are one part; the group turns it by 360° / n about the axis through the
                origin, and its v groups also mirror it across planes holding the axis, the first
                holding {details.domain.dimension === 'three'
                    ? 'the first other axis (x about z or y, y about x)'
                    : 'x'}. Cₛ is that mirror alone.
            </p>
        {/if}
        <ul>
            <li>Copies of a solid or shape fill one union of its material.</li>
            <!-- prettier-ignore -->
            <li>
                Fields inside may use the copy's index to make copies differ: {kind === 'array'
                    ? '$i, $j and $k, its place along each step'
                    : '$n, its number'}, as in
                <code>1 + 0.2 * {kind === 'array' ? '$i' : '$n'}</code>.
            </li>
            <!-- prettier-ignore -->
            <li>
                Elements and outputs in it copy with it, named by their copy as
                <code>load[2]</code>.
            </li>
        </ul>
    {/if}
{/snippet}

{#snippet loadRow(entry: Load, depth: number)}
    {@const key = loadKey(entry)}
    {@const chosen = load?.section === entry.section && load.id === entry.id}
    {@const isPicked = pickedLoads.includes(key)}
    {@const inSelection = selectionCount > 1 && loadPicks.includes(key)}
    {@const through = ui.clickThroughDevices(store.id).includes(key)}
    {@const hidden = ui.hiddenDevices(store.id).includes(key)}
    {@const enabled = loadEnabled(entry)}
    <li
        role="option"
        aria-selected={chosen || isPicked}
        draggable="true"
        ondragstart={() => (draggedLoad = entry)}
        ondragend={() => ((draggedLoad = null), (drop = null))}
        class={[
            'group mx-2 flex cursor-pointer items-center gap-2 rounded-md py-1 pr-2.5 transition-colors',
            chosen ? 'tree-selected' : isPicked ? 'tree-picked' : 'hover:bg-row',
            ((draggedLoad?.section === entry.section && draggedLoad.id === entry.id) ||
                (shown != null &&
                    !isLoadOfTag(details, shown, entry.section, {
                        id: entry.id,
                        parent: entry.parent
                    }))) &&
                'opacity-40'
        ]}
        style:padding-left="{0.625 + depth + (depth ? 0.5 : 0)}rem"
        title="{loadLabels[entry.section]} {entry.name}"
        onclick={(event) => pick(event, key, () => selectLoad(store.id, entry.section, entry.id))}
        onkeydown={() => {}}>
        <Icon icon={loadIcons[entry.section]} class="text-muted size-3.5 shrink-0" />
        <span class={['min-w-0 truncate', !enabled && 'text-muted line-through']}>
            {entry.name}
        </span>
        {@render tagChips(entry.tags)}
        <span class="ml-auto flex shrink-0 items-center">
            <button
                type="button"
                class={[
                    'hover:text-fg rounded p-0.5',
                    hidden
                        ? 'text-accent'
                        : 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
                ]}
                title={hidden
                    ? 'Hidden in the views, still in the model: click to show it'
                    : 'Hide in the views; it stays in the model'}
                aria-label="Hidden in the views"
                aria-pressed={hidden}
                onclick={(event) => {
                    event.stopPropagation();
                    if (inSelection) hideSelection(!hidden);
                    else ui.toggleHiddenDevice(store.id, key);
                }}>
                <Icon icon={hidden ? eyeOff : eye} class="size-3.5" />
            </button>
            <button
                type="button"
                class={[
                    'hover:text-fg rounded p-0.5',
                    through
                        ? 'text-accent'
                        : 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
                ]}
                title={through
                    ? 'Ignores clicks in the views: click to make it pickable again'
                    : 'Ignore clicks in the views, to pick what lies behind it'}
                aria-label="Ignores clicks in the views"
                aria-pressed={through}
                onclick={(event) => {
                    event.stopPropagation();
                    ui.toggleClickThroughDevice(store.id, key);
                }}>
                <Icon icon={through ? pointerBan : pointer} class="size-3.5" />
            </button>
            <button
                type="button"
                class={[
                    'hover:text-fg rounded p-0.5',
                    enabled
                        ? 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
                        : 'text-accent'
                ]}
                title={enabled ? 'Disable: leave it out of the model' : 'Enable'}
                aria-label="Enabled"
                aria-pressed={enabled}
                onclick={(event) => {
                    event.stopPropagation();
                    if (inSelection) enableSelection(!enabled);
                    else
                        attempt(() =>
                            edits[entry.section].update(store, entry.id, { enabled: !enabled })
                        );
                }}>
                <Icon icon={enabled ? power : powerOff} class="size-3.5" />
            </button>
        </span>
    </li>
{/snippet}

{#snippet rowToggles(id: number, enabled: boolean, placed: boolean)}
    {@const through = ui.clickThrough(store.id).includes(id)}
    {@const hidden = ui.hidden(store.id).includes(id)}
    <span class={['flex shrink-0 items-center', !placed && 'ml-auto']}>
        <button
            type="button"
            class={[
                'hover:text-fg rounded p-0.5',
                hidden
                    ? 'text-accent'
                    : 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
            ]}
            title={hidden
                ? 'Hidden in the views, still in the model: click to show it'
                : 'Hide in the views; it stays in the model'}
            aria-label="Hidden in the views"
            aria-pressed={hidden}
            onclick={(event) => {
                event.stopPropagation();
                if (selectionCount > 1 && combining.includes(id)) hideSelection(!hidden);
                else ui.toggleHidden(store.id, id);
            }}>
            <Icon icon={hidden ? eyeOff : eye} class="size-3.5" />
        </button>
        <button
            type="button"
            class={[
                'hover:text-fg rounded p-0.5',
                through
                    ? 'text-accent'
                    : 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
            ]}
            title={through
                ? 'Ignores clicks in the views: click to make it pickable again'
                : 'Ignore clicks in the views, to pick what lies behind it'}
            aria-label="Ignores clicks in the views"
            aria-pressed={through}
            onclick={(event) => {
                event.stopPropagation();
                ui.toggleClickThrough(store.id, id);
            }}>
            <Icon icon={through ? pointerBan : pointer} class="size-3.5" />
        </button>
        <button
            type="button"
            class={[
                'hover:text-fg rounded p-0.5',
                enabled
                    ? 'text-muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100'
                    : 'text-accent'
            ]}
            title={enabled ? 'Disable: leave it out of the model' : 'Enable'}
            aria-label="Enabled"
            aria-pressed={enabled}
            onclick={(event) => {
                event.stopPropagation();
                if (selectionCount > 1 && combining.includes(id)) enableSelection(!enabled);
                else attempt(() => patch(id, { enabled: !enabled }));
            }}>
            <Icon icon={enabled ? power : powerOff} class="size-3.5" />
        </button>
    </span>
{/snippet}

{#snippet leftOut(setups: string[])}
    {#if setups.length}
        <span
            class="text-faint shrink-0 text-xs"
            title="Left out by {setups.map((name) => `‘${name}’`).join(', ')}">
            off in {setups.length}
            {setups.length === 1 ? 'setup' : 'setups'}
        </span>
    {/if}
{/snippet}

{#snippet placeMarks(node: NodeInfo)}
    {#if node.place}
        <span class="text-muted shrink-0" title="Placed on an anchor">
            <Icon icon={anchorIcon} class="size-3" />
        </span>
    {/if}
    {#if node.top_level}
        <span class="text-muted shrink-0" title="Top level: no parent's transform applies">
            <Icon icon={topLevelIcon} class="size-3" />
        </span>
    {/if}
{/snippet}

{#snippet tagChips(tags: string[])}
    {#each tags as tag (tag)}
        <span class="bg-row text-muted shrink-0 rounded px-1 text-[0.65rem]" title="Tag">
            {tag}
        </span>
    {/each}
{/snippet}

{#snippet tagsField(id: number, tags: string[])}
    <div class="grid gap-1">
        <span class="label flex items-center gap-1">
            Tags
            <Help title="Tags">
                <p>Tags group nodes across the tree; a group's tags cover what is in it.</p>
                <p>Separate them with commas.</p>
            </Help>
        </span>
        <TextCell
            boxed
            label="Tags"
            placeholder="none"
            value={tags.join(', ')}
            commit={(text) => patch(id, { tags: parseTags(text) })} />
    </div>
{/snippet}

{#snippet dropLine(row: Row)}
    {#if drop?.row === row && drop.place !== 'into'}
        <!-- Indented to the depth the entry lands at. -->
        <span
            class={[
                'bg-accent pointer-events-none absolute right-0 h-0.5 rounded-full',
                drop.place === 'before' ? '-top-px' : '-bottom-px'
            ]}
            style:left="{drop.place === 'end'
                ? 0.25
                : 0.25 + row.depth + (opensInto(drop) ? 1 : 0)}rem">
            <span
                class="border-accent bg-panel absolute -top-[3px] -left-1 size-2 rounded-full border-2">
            </span>
        </span>
    {/if}
{/snippet}

{#snippet materialPicker(id: number, value: number | null | undefined, holder: boolean)}
    {@const around = fillerAround(details, details.geometry.find((n) => n.id === id)?.parent)}
    {#if around}
        <div class="flex flex-col gap-1">
            <span class="label">Material</span>
            <span
                class="text-muted flex h-8 items-center text-sm"
                title="An operand is filled with its boolean's, offset's or shell's material">
                of ‘{around.name}’
                {#if value != null}
                    <button
                        type="button"
                        class="text-warning ml-2 text-xs underline"
                        title="An operand's own material is not used"
                        onclick={() => attempt(() => patch(id, { material: null }))}>
                        clear its own
                    </button>
                {/if}
            </span>
        </div>
    {:else}
        <label class="flex flex-col gap-1">
            <span class="label">Material</span>
            <select
                class="control"
                value={value ?? ''}
                onchange={(event) =>
                    attempt(() =>
                        patch(id, {
                            material:
                                event.currentTarget.value === ''
                                    ? null
                                    : Number(event.currentTarget.value)
                        })
                    )}>
                {#if value == null}
                    <option value="" disabled>{holder ? '(choose one)' : '(none)'}</option>
                {/if}
                {#each details.materials as material (material.id)}
                    <option value={material.id}>{material.name}</option>
                {/each}
            </select>
        </label>
    {/if}
{/snippet}

<div class="flex h-full min-h-0">
    <div class="border-line flex min-h-0 shrink-0 flex-col border-r" style:width="{ui.listWidth}px">
        <div
            class="border-line flex min-h-9 shrink-0 flex-wrap items-center gap-1 border-b px-3 py-1">
            <h2 class="font-semibold">Geometry</h2>
            <span class="label">{details.geometry.length}</span>
            <button
                type="button"
                class="btn btn-sm text-accent hover:bg-hover ml-auto size-7 px-0"
                title={parent == null ? `Add a ${noun}` : `Add a ${noun} inside`}
                aria-label="Add a {noun}"
                onclick={addObject}>
                <span class="relative">
                    <Icon icon={space ? boxIcon : squareIcon} class="size-3.5" />
                    <Icon
                        icon={plus}
                        class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
                </span>
            </button>
            <button
                type="button"
                class="btn btn-sm text-accent hover:bg-hover size-7 px-0"
                title={parent == null ? 'Add a group' : 'Add a group inside'}
                aria-label="Add a group"
                onclick={addGroup}>
                <span class="relative">
                    <Icon icon={shapes} class="size-3.5" />
                    <Icon
                        icon={plus}
                        class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
                </span>
            </button>
            {#each booleans ? ((space ? ['sheet', 'polygon', 'wire'] : ['sheet']) as ('sheet' | 'polygon' | 'wire')[]) : [] as kind (kind)}
                <button
                    type="button"
                    class="btn btn-sm text-accent hover:bg-hover size-7 px-0"
                    title={addTitles[kind]}
                    aria-label={addLabels[kind]}
                    onclick={() => addConductor(kind)}>
                    <span class="relative">
                        <Icon icon={addIcons[kind]} class="size-3.5" />
                        <Icon
                            icon={plus}
                            class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
                    </span>
                </button>
            {/each}
            {#if space}
                <button
                    type="button"
                    class="btn btn-sm text-accent hover:bg-hover size-7 px-0"
                    title="Import a KiCad board (.kicad_pcb)"
                    aria-label="Import a KiCad board"
                    onclick={importBoard}>
                    <span class="relative">
                        <Icon icon={boardIcon} class="size-3.5" />
                        <Icon
                            icon={plus}
                            class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
                    </span>
                </button>
                <button
                    type="button"
                    class="btn btn-sm text-accent hover:bg-hover size-7 px-0"
                    title="Draw a board here: an outline and a two-layer stackup to draw copper on"
                    aria-label="Draw a board"
                    onclick={drawBoard}>
                    <Icon icon={boardIcon} class="size-3.5" />
                </button>
                <dialog
                    bind:this={boardDialog}
                    aria-label="Import a KiCad board"
                    class="bg-panel border-line text-fg m-auto w-[34rem] max-w-[calc(100vw-2rem)] rounded-lg border p-0 shadow-2xl backdrop:bg-black/40"
                    onclose={() => (pickedBoard = null)}>
                    <form
                        method="dialog"
                        class="grid gap-3 p-4"
                        onsubmit={(event) => {
                            event.preventDefault();
                            finishBoardImport();
                        }}>
                        <h2 class="font-semibold">
                            {pickedBoard?.board ? 'Re-import' : 'Import'}
                            {pickedBoard?.name ?? 'board'}
                        </h2>
                        <p class="text-muted text-sm">
                            {#if pickedBoard?.board}
                                Which of the file's values should be parameters from now on? Checked
                                kinds are added where missing; unchecked ones are removed, the board
                                then taking the file's values.
                            {:else}
                                Which of the file's values should become parameters? You can change
                                or sweep those; the others stay as the file gives them.
                            {/if}
                        </p>
                        {#if pickedBoard}
                            <div class="grid gap-1">
                                <span class="label">The file's stackup, top first</span>
                                <table class="text-xs tabular-nums">
                                    <thead class="text-muted text-left">
                                        <tr>
                                            <th class="font-normal">Layer</th>
                                            <th class="font-normal">Thickness ({unit})</th>
                                            <th class="font-normal">Material</th>
                                            <th class="font-normal">εr</th>
                                            <th class="font-normal">tan δ</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {#each pickedBoard.view.layers as layer (layer.name)}
                                            <tr>
                                                <td>{layer.name}</td>
                                                <td>
                                                    {#if layer.copper}
                                                        {layer.thickness == null
                                                            ? '—'
                                                            : formatNumber(layer.thickness)}
                                                    {:else}
                                                        {formatNumber(layer.top - layer.bottom)}
                                                    {/if}
                                                </td>
                                                <td>{layer.copper ? 'copper' : layer.material}</td>
                                                <td>{layer.epsilon_r ?? ''}</td>
                                                <td>{layer.loss_tangent ?? ''}</td>
                                            </tr>
                                        {/each}
                                    </tbody>
                                </table>
                            </div>
                        {/if}
                        <label class="flex items-start gap-2 text-sm">
                            <input type="checkbox" bind:checked={boardChoice.thickness} />
                            <span>
                                Dielectric thicknesses
                                <code class="text-muted text-xs">pcb_h_…</code>
                            </span>
                        </label>
                        <label class="flex items-start gap-2 text-sm">
                            <input type="checkbox" bind:checked={boardChoice.copper} />
                            <span>
                                Copper thicknesses
                                <code class="text-muted text-xs">pcb_t_…</code>
                            </span>
                        </label>
                        <label class="flex items-start gap-2 text-sm">
                            <input type="checkbox" bind:checked={boardChoice.dielectric} />
                            <span>
                                Dielectric εr and tan δ
                                <code class="text-muted text-xs">pcb_er_…, pcb_tand_…</code>
                            </span>
                        </label>
                        <label class="flex items-start gap-2 text-sm">
                            <input type="checkbox" bind:checked={boardChoice.parts} />
                            <span>
                                Part values
                                <code class="text-muted text-xs">pcb_c1, pcb_l2, …</code>
                            </span>
                        </label>
                        <p class="text-muted text-xs">
                            A re-import sets those still holding a plain number to the file's new
                            values and keeps those you made expressions of. Each part keeps its
                            element, with what you changed on it.
                        </p>
                        <div class="flex justify-end gap-2">
                            <button
                                type="button"
                                class="btn btn-sm"
                                onclick={() => boardDialog?.close()}>
                                Cancel
                            </button>
                            <button type="submit" class="btn btn-sm btn-primary">
                                {pickedBoard?.board ? 'Re-import' : 'Import'}
                            </button>
                        </div>
                    </form>
                </dialog>
                <button
                    type="button"
                    class="btn btn-sm text-accent hover:bg-hover size-7 px-0"
                    title="Import a triangle mesh (.stl)"
                    aria-label="Import a triangle mesh"
                    onclick={importMesh}>
                    <span class="relative">
                        <Icon icon={meshIcon} class="size-3.5" />
                        <Icon
                            icon={plus}
                            class="bg-panel absolute -right-1.5 -bottom-1 size-2.5 rounded-full" />
                    </span>
                </button>
            {/if}
        </div>
        {#if tags.length}
            <div
                class="border-line text-muted flex h-8 shrink-0 items-center gap-1 border-b px-3 text-xs">
                <label class="flex min-w-0 items-center gap-1">
                    <span>Tag</span>
                    <select
                        class="control h-6 min-w-0 py-0 text-xs"
                        value={shownTag ?? ''}
                        onchange={(event) => (shownTag = event.currentTarget.value || null)}>
                        <option value="">(all nodes)</option>
                        {#each tags as info (info.tag)}
                            <option value={info.tag}>{info.tag}</option>
                        {/each}
                    </select>
                </label>
                {#if shown}
                    <button
                        type="button"
                        class="btn btn-ghost btn-sm text-accent ml-auto"
                        title="Enable the nodes that carry ‘{shown.tag}’, and keep its layer or net on boards"
                        onclick={() => switchTag(shown.tag, true)}>
                        Enable
                    </button>
                    <button
                        type="button"
                        class="btn btn-ghost btn-sm text-accent"
                        title="Disable the nodes that carry ‘{shown.tag}’, and leave its layer or net out of boards"
                        onclick={() => switchTag(shown.tag, false)}>
                        Disable
                    </button>
                {/if}
            </div>
        {/if}
        <div class="border-line flex h-9 shrink-0 items-center gap-0.5 border-b px-2">
            {#each filters as filter (filter.key)}
                {@const on = ui.treeShows(filter.key)}
                <button
                    type="button"
                    class={[
                        'flex size-7 items-center justify-center rounded-md transition-colors',
                        on ? 'text-accent bg-accent-soft' : 'text-muted hover:text-fg hover:bg-row'
                    ]}
                    title={on
                        ? `${filter.label} listed: click to hide them in the tree`
                        : `List ${filter.label.toLowerCase()} in the tree`}
                    aria-label="List {filter.label.toLowerCase()}"
                    aria-pressed={on}
                    onclick={() => ui.toggleTreeFilter(filter.key)}>
                    <Icon icon={filter.icon} class="size-3.5" />
                </button>
            {/each}
            <span class="bg-line mx-1 h-4 w-px"></span>
            <ElementsEditor {store} part="add" inside={selectedNodeId} />
            <ExcitationsEditor {store} part="add" inside={selectedNodeId} />
            <OutputsEditor {store} part="add" inside={selectedNodeId} />
        </div>
        {#if selectionCount > 1}
            {@const anyShown =
                combining.some((id) => !ui.hidden(store.id).includes(id)) ||
                loadPicks.some((key) => !ui.hiddenDevices(store.id).includes(key))}
            {@const anyEnabled =
                combining.some((id) => nodeOf(details, id)?.enabled) ||
                pickedEntries().some(loadEnabled)}
            <div
                class="border-line text-muted flex h-8 shrink-0 items-center gap-1 border-b px-3 text-xs">
                <span
                    class="mr-auto min-w-0 truncate"
                    title="Shift-click picks a range, Ctrl-click one more">
                    {selectionCount} selected
                </span>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm text-accent size-7 px-0"
                    title={anyShown ? 'Hide them in the views' : 'Show them in the views'}
                    aria-label={anyShown ? 'Hide the selection' : 'Show the selection'}
                    onclick={() => hideSelection(anyShown)}>
                    <Icon icon={anyShown ? eyeOff : eye} class="size-4" />
                </button>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm text-accent size-7 px-0"
                    title={anyEnabled ? 'Disable them: leave them out of the model' : 'Enable them'}
                    aria-label={anyEnabled ? 'Disable the selection' : 'Enable the selection'}
                    onclick={() => enableSelection(!anyEnabled)}>
                    <Icon icon={anyEnabled ? powerOff : power} class="size-4" />
                </button>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm text-danger size-7 px-0"
                    title="Delete them and what they hold"
                    aria-label="Delete the selection"
                    onclick={deleteSelection}>
                    <Icon icon={trashIcon} class="size-4" />
                </button>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm size-7 px-0"
                    title="Clear the selection"
                    aria-label="Clear the selection"
                    onclick={() => {
                        clearPicks();
                        select(store.id, 'geometry', null);
                    }}>
                    <Icon icon={closeIcon} class="size-4" />
                </button>
            </div>
        {/if}
        {#if booleans}
            <div
                class="border-line text-muted flex h-8 shrink-0 items-center gap-1 border-b px-3 text-xs">
                {#if combining.length}
                    <span class="mr-auto min-w-0 truncate">
                        {combining.length === 1
                            ? 'New boolean from the selection'
                            : `New boolean from ${combining.length} nodes`}
                    </span>
                    {#each ['union', 'subtract', 'intersect'] as const as operation (operation)}
                        <button
                            type="button"
                            class="btn btn-ghost btn-sm text-accent size-7 px-0"
                            title="{operationLabels[
                                operation
                            ]}: a new boolean of {combining.length === 1
                                ? 'the selected node'
                                : 'the selected and Ctrl-clicked nodes, in that order'}"
                            aria-label={operationLabels[operation]}
                            onclick={() => combineInto(operation)}>
                            <Icon icon={operationIcons[operation]} class="size-4" />
                        </button>
                    {/each}
                {:else}
                    <span class="min-w-0 truncate">Ctrl- or Shift-click nodes to combine them</span>
                {/if}
            </div>
        {/if}
        {#if combining.length}
            <div
                class="border-line text-muted flex h-8 shrink-0 items-center gap-1 border-b px-3 text-xs">
                <span
                    class="mr-auto min-w-0 truncate"
                    title="Put the selection in a new node that repeats it: an array, a mirror{booleans
                        ? ', polar copies or a symmetric set'
                        : ''}">
                    {combining.length === 1
                        ? 'Repeat the selection'
                        : `Repeat ${combining.length} nodes`}
                </span>
                {#each copyKinds as kind (kind)}
                    <button
                        type="button"
                        class="btn btn-ghost btn-sm text-accent size-7 px-0"
                        title="{label(kind)}: put {combining.length === 1
                            ? 'the selected node'
                            : 'the selected nodes'} in a new {kind} node, which copies it"
                        aria-label={label(kind)}
                        onclick={() => copyInto(kind)}>
                        <Icon icon={copyIcons[kind]} class="size-4" />
                    </button>
                {/each}
            </div>
            <div
                class="border-line text-muted flex h-8 shrink-0 items-center gap-1 border-b px-3 text-xs">
                <span
                    class="mr-auto min-w-0 truncate"
                    title="Put the selected node in a new offset, which grows or shrinks it, or a shell, which keeps a wall along its surface">
                    {combining.length === 1
                        ? 'Grow or wall the selection'
                        : 'Grow or wall one node: select one'}
                </span>
                {#each ['offset', 'shell'] as const as kind (kind)}
                    <button
                        type="button"
                        class="btn btn-ghost btn-sm text-accent size-7 px-0"
                        disabled={combining.length !== 1}
                        title={kind === 'offset'
                            ? 'Offset: put the selected node in a new offset, which grows it'
                            : 'Shell: put the selected node in a new shell, a wall inside its surface'}
                        aria-label={label(kind)}
                        onclick={() => wrapInto(kind)}>
                        <Icon icon={holderIcons[kind]} class="size-4" />
                    </button>
                {/each}
            </div>
            {#if lofting}
                <div
                    class="border-line text-muted flex h-8 shrink-0 items-center gap-1 border-b px-3 text-xs">
                    <span
                        class="mr-auto min-w-0 truncate"
                        title="Put the selected sheets in a new loft, the solid ruled between them">
                        Loft the sheets
                    </span>
                    <button
                        type="button"
                        class="btn btn-ghost btn-sm text-accent size-7 px-0"
                        title="Loft: put the selected sheets in a new loft, ordered by where they lie"
                        aria-label="Loft"
                        onclick={loftInto}>
                        <Icon icon={loftIcon} class="size-4" />
                    </button>
                </div>
            {/if}
        {/if}
        <ul
            class="flex min-h-0 flex-1 flex-col gap-px overflow-auto py-2 outline-none"
            role="listbox"
            aria-label="Geometry"
            aria-multiselectable="true"
            tabindex="0"
            onkeydown={keydown}
            onclick={(event) => {
                // The empty space below the rows clears the selection and the picked nodes.
                if (event.target !== event.currentTarget) return;
                clearPicks();
                select(store.id, 'geometry', null);
            }}
            ondragover={listDragOver}
            ondrop={dropOn}
            ondragleave={(event) => {
                const into = event.relatedTarget as Element | null;
                if (!into || !event.currentTarget.contains(into)) drop = null;
            }}>
            {#each rows as row, index (row.item.id)}
                {@const isPicked = picked.includes(row.item.id)}
                {#if row.kind === 'leaf'}
                    {@const entry = row.item}
                    {@const material = materialOf(
                        entry.kind === 'mesh' ? entry.material : conductorMaterial(details, entry)
                    )}
                    {@const chosen = entry.id === (conductor ?? meshNode)?.id}
                    <li
                        role="option"
                        aria-selected={chosen || isPicked}
                        draggable="true"
                        ondragstart={() => (dragged = entry.id)}
                        ondragend={() => ((dragged = null), (drop = null))}
                        ondragover={(event) => dragOver(event, row)}
                        ondrop={dropOn}
                        class={[
                            'group relative mx-2 cursor-pointer rounded-md py-1.5 pr-2.5 transition-colors',
                            chosen ? 'tree-selected' : isPicked ? 'tree-picked' : 'hover:bg-row',
                            drop?.row === row && drop.place === 'into' && 'ring-accent ring-1',
                            (isDragged(row) || dimmed(row.item.id)) && 'opacity-40'
                        ]}
                        style:padding-left="{0.625 + row.depth + (row.depth ? 0.5 : 0)}rem"
                        onclick={(event) => choose(event, row)}
                        onkeydown={() => {}}>
                        <div class="flex items-center gap-2">
                            {#if entry.kind === 'board'}
                                <button
                                    type="button"
                                    class="text-muted hover:text-fg -ml-5 size-4 shrink-0"
                                    aria-label={collapsed.has(entry.id) ? 'Expand' : 'Collapse'}
                                    onclick={(event) => {
                                        event.stopPropagation();
                                        toggle(entry.id);
                                    }}>
                                    <Icon
                                        icon={chevron}
                                        class={[
                                            'size-3.5 transition-transform',
                                            !collapsed.has(entry.id) && 'rotate-90'
                                        ]} />
                                </button>
                            {/if}
                            <span
                                class="shrink-0"
                                title={label(entry.kind)}
                                style:color={material ? cssColor(material) : undefined}>
                                <Icon
                                    icon={entry.kind === 'mesh'
                                        ? meshIcon
                                        : conductorIcons[entry.kind]}
                                    class="size-3" />
                            </span>
                            <span
                                class="truncate"
                                class:text-muted={!entry.enabled}
                                class:line-through={!entry.enabled}
                                title={entry.enabled
                                    ? undefined
                                    : `${entry.name}: disabled, left out of the model`}>
                                {entry.name}
                            </span>
                            {@render leftOut(setupsLeavingOut(details, entry.id, entry.parent))}
                            {@render placeMarks(entry)}
                            {@render tagChips(entry.tags ?? [])}
                            {@render rowToggles(entry.id, entry.enabled, !entry.enabled)}
                            {#if entry.kind === 'board' && entry.source}
                                {@const board = entry}
                                <button
                                    type="button"
                                    class="text-muted hover:text-fg shrink-0 rounded p-0.5 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                                    title="Re-import the board from its file, keeping its settings"
                                    aria-label="Re-import {entry.name}"
                                    onclick={(event) => {
                                        event.stopPropagation();
                                        reimportBoard(board);
                                    }}>
                                    <Icon icon={reimportIcon} class="size-3.5" />
                                </button>
                            {/if}
                        </div>
                        <div class="text-muted truncate pl-5 text-xs tabular-nums">
                            {label(entry.kind).toLowerCase()} · {entry.kind === 'board'
                                ? ''
                                : `${material?.name ?? 'no material'} · `}{entry.kind === 'mesh'
                                ? meshSummary(meshView(details, entry), entry, unit)
                                : conductorSummary(details, entry, unit)}
                        </div>
                        {@render dropLine(row)}
                    </li>
                {:else if row.kind !== 'object'}
                    {@const entry = row.item}
                    {@const fill = entry.kind === 'boolean' ? materialOf(entry.material) : null}
                    <li
                        role="option"
                        aria-selected={entry.id === group?.id || isPicked}
                        draggable="true"
                        ondragstart={() => (dragged = entry.id)}
                        ondragend={() => ((dragged = null), (drop = null))}
                        ondragover={(event) => dragOver(event, row)}
                        ondrop={dropOn}
                        class={[
                            'group relative mx-2 flex cursor-pointer items-center gap-1 rounded-md py-1.5 pr-2.5 transition-colors',
                            entry.id === group?.id
                                ? 'tree-selected'
                                : isPicked
                                  ? 'tree-picked'
                                  : 'hover:bg-row',
                            drop?.row === row && drop.place === 'into' && 'ring-accent ring-1',
                            (isDragged(row) || dimmed(row.item.id)) && 'opacity-40'
                        ]}
                        style:padding-left="{0.25 + row.depth}rem"
                        onclick={(event) => choose(event, row)}
                        onkeydown={() => {}}>
                        {#if isBoardLeaf(entry, details)}
                            <span class="size-5 shrink-0"></span>
                        {:else}
                            <button
                                type="button"
                                class="text-muted hover:text-fg size-5 shrink-0"
                                aria-label={isCollapsed(folded, entry) ? 'Expand' : 'Collapse'}
                                onclick={(event) => {
                                    event.stopPropagation();
                                    toggle(entry.id);
                                }}>
                                <Icon
                                    icon={chevron}
                                    class={[
                                        'size-3.5 transition-transform',
                                        !isCollapsed(folded, entry) && 'rotate-90'
                                    ]} />
                            </button>
                        {/if}
                        {#if entry.kind === 'boolean'}
                            <span
                                class="shrink-0 rounded-sm"
                                title="{operationLabels[entry.operation]}{fill
                                    ? ` · ${fill.name}`
                                    : ''}"
                                style:color={fill ? cssColor(fill) : undefined}>
                                <Icon
                                    icon={operationIcons[entry.operation]}
                                    class={['size-3.5', !fill && 'text-muted']} />
                            </span>
                        {:else if entry.kind !== 'group'}
                            <span class="shrink-0" title={label(entry.kind)}>
                                <Icon icon={holderIcons[entry.kind]} class="text-accent size-3.5" />
                            </span>
                        {:else}
                            <Icon icon={shapes} class="text-muted size-3.5 shrink-0" />
                        {/if}
                        <span
                            class="truncate"
                            class:text-muted={!entry.enabled}
                            class:line-through={!entry.enabled}
                            title={entry.enabled
                                ? undefined
                                : `${entry.name}: disabled, left out of the model`}>
                            {entry.name}
                        </span>
                        {@render leftOut(setupsLeavingOut(details, entry.id, entry.parent))}
                        {@render placeMarks(entry)}
                        {@render tagChips(ownTags(entry))}
                        <span class="text-muted ml-auto text-xs">
                            {entry.enabled && !isBoardLeaf(entry, details) ? row.size : ''}
                        </span>
                        {@render rowToggles(entry.id, entry.enabled, true)}
                        {@render dropLine(row)}
                    </li>
                {:else}
                    {@const entry = row.item}
                    {@const operand = isOperand(details, entry)}
                    {@const material = operand ? null : materialOf(entry.material)}
                    <li
                        role="option"
                        aria-selected={entry.id === object?.id || isPicked}
                        draggable="true"
                        ondragstart={() => (dragged = entry.id)}
                        ondragend={() => ((dragged = null), (drop = null))}
                        ondragover={(event) => dragOver(event, row)}
                        ondrop={dropOn}
                        class={[
                            'group relative mx-2 cursor-pointer rounded-md py-1.5 pr-2.5 transition-colors',
                            entry.id === object?.id
                                ? 'tree-selected'
                                : isPicked
                                  ? 'tree-picked'
                                  : 'hover:bg-row',
                            drop?.row === row && drop.place === 'into' && 'ring-accent ring-1',
                            (isDragged(row) || dimmed(row.item.id)) && 'opacity-40'
                        ]}
                        style:padding-left="{0.625 + row.depth + (row.depth ? 0.5 : 0)}rem"
                        onclick={(event) => choose(event, row)}
                        onkeydown={() => {}}>
                        <div class="flex items-center gap-2">
                            <span
                                class={[
                                    'border-line-strong size-3 shrink-0 rounded-sm border',
                                    operand && 'border-dashed'
                                ]}
                                style:background={material ? cssColor(material) : undefined}>
                            </span>
                            <span
                                class="truncate"
                                class:text-muted={!entry.enabled}
                                class:line-through={!entry.enabled}
                                title={entry.enabled
                                    ? undefined
                                    : `${entry.name}: disabled, left out of the model`}>
                                {entry.name}
                            </span>
                            {@render leftOut(setupsLeavingOut(details, entry.id, entry.parent))}
                            {@render placeMarks(entry)}
                            {@render tagChips(entry.tags ?? [])}
                            {@render rowToggles(entry.id, entry.enabled, !entry.enabled)}
                        </div>
                        <div class="text-muted truncate pl-5 text-xs tabular-nums">
                            {operand ? '' : `${material?.name ?? 'no material'} · `}{bounds(entry)}
                        </div>
                        {@render dropLine(row)}
                    </li>
                {/if}
                {#each loadsAfter.get(index) ?? [] as entry (`${entry.section}-${entry.id}`)}
                    {@render loadRow(entry, entry.depth)}
                {/each}
            {:else}
                {#if ui.treeShows('geometry')}
                    <li class="text-muted px-3 py-2">No {noun}s: the domain has no size yet.</li>
                {/if}
            {/each}
            {#each topLoads as entry (`${entry.section}-${entry.id}`)}
                {@render loadRow(entry, 0)}
            {/each}
        </ul>
    </div>
    <PaneResizer pane="list" />

    <WorkspaceCanvas />

    {#if canvas()}
        <PaneResizer pane="form" />
    {/if}

    <div class={formPane(canvas())} style:width={formWidth(canvas())}>
        {#if load && loadLists[load.section].some((entry) => entry.id === load.id)}
            {@const target = load}
            {#key `${target.section}/${target.id}`}
                {#if target.section === 'elements'}
                    <ElementsEditor {store} part="form" id={target.id} />
                {:else if target.section === 'excitations'}
                    <ExcitationsEditor {store} part="form" id={target.id} />
                {:else}
                    <OutputsEditor {store} part="form" id={target.id} />
                {/if}
            {/key}
            {@const info = loadLists[target.section].find((entry) => entry.id === target.id)!}
            <div class="grid max-w-2xl gap-1 px-5 pb-5">
                <span class="label flex items-center gap-1">
                    Tags
                    <Help title="Tags">
                        <p>
                            Tags group nodes, elements, excitations and outputs across the tree; a
                            node's tags cover what sits in it.
                        </p>
                        <p>Separate them with commas.</p>
                    </Help>
                </span>
                <TextCell
                    boxed
                    label="Tags"
                    placeholder="none"
                    value={(info.tags ?? []).join(', ')}
                    commit={(text) =>
                        attempt(() =>
                            edits[target.section].update(store, target.id, {
                                tags: parseTags(text)
                            })
                        )} />
            </div>
        {:else if object}
            {@const target = object}
            {@const local = shapeBounds(target)}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Name
                            <Help title={label(target.kind)}>{@render kindHelp(target.kind)}</Help>
                        </span>
                        <TextCell
                            boxed
                            label="{label('object')} name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    {@render materialPicker(target.id, target.material, false)}
                    {@render tagsField(target.id, target.tags ?? [])}
                    <button
                        type="button"
                        class="btn btn-danger"
                        onclick={() => removeObject(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if flat || space}
                    <section class="grid gap-2">
                        <ShapeFields
                            shape={target.shape}
                            sampled={target.sampled}
                            {unit}
                            {space}
                            commit={(shape) => patch(target.id, { shape })} />
                    </section>
                {:else}
                    {@const range = zRange(target.shape)}
                    <section class="grid gap-2">
                        <h3 class="font-semibold">Interval along z</h3>
                        <div class="grid grid-cols-2 gap-3">
                            <ExprInput
                                label="Start"
                                {unit}
                                info={range.start}
                                commit={(start) =>
                                    patch(target.id, {
                                        shape: interval(start, range.end.expression)
                                    })} />
                            <ExprInput
                                label="End"
                                {unit}
                                info={range.end}
                                commit={(end) =>
                                    patch(target.id, {
                                        shape: interval(range.start.expression, end)
                                    })} />
                        </div>
                    </section>
                {/if}
                <PlaceFields {details} {target} commit={(fields) => patch(target.id, fields)} />
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    {space}
                    center={space ? null : local && middle(local)}
                    commit={(transform) => patch(target.id, { transform })} />
                {@render boxInfo(target.id)}
            </div>
        {:else if conductor && isDrawnBoard(conductor)}
            {@const target = conductor}
            <DrawnBoard {store} board={target as BoardInfo} node={target} {unit} />
            <div class="grid max-w-2xl gap-5 px-5 pb-5">
                <PlaceFields {details} {target} commit={(fields) => patch(target.id, fields)} />
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    {space}
                    center={null}
                    commit={(transform) => patch(target.id, { transform })} />
            </div>
        {:else if conductor}
            {@const target = conductor}
            {@const profileOf =
                target.kind === 'sheet' ? (profileHolder(details, target) ?? undefined) : undefined}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Name
                            <Help title={label(target.kind)}>{@render kindHelp(target.kind)}</Help>
                        </span>
                        <TextCell
                            boxed
                            label="{label(target.kind)} name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    {#if profileOf}
                        <div class="flex flex-col gap-1">
                            <span class="label">Conductor</span>
                            <span
                                class="text-muted flex h-8 items-center text-sm"
                                title="A profile is filled with its sweep's material">
                                profile of ‘{profileOf.name}’
                            </span>
                        </div>
                    {:else if target.kind !== 'board'}
                        <label class="flex flex-col gap-1">
                            <span class="label">Conductor</span>
                            <select
                                class="control"
                                value={conductorMaterial(details, target)}
                                onchange={(event) =>
                                    attempt(() =>
                                        patch(target.id, {
                                            material: Number(event.currentTarget.value)
                                        })
                                    )}>
                                {#each conductors as material (material.id)}
                                    <option value={material.id}>{material.name}</option>
                                {/each}
                            </select>
                        </label>
                    {/if}
                    {@render tagsField(target.id, target.tags ?? [])}
                    {#if space && target.kind === 'sheet' && !profileOf}
                        {@const sheet = target}
                        {#each ['extrude', 'revolve'] as const as kind (kind)}
                            <button
                                type="button"
                                class="btn"
                                title={kind === 'extrude'
                                    ? 'Put the sheet in a new extrude: a solid it sweeps along its axis'
                                    : 'Put the sheet in a new revolve: a solid it sweeps about a line in its plane'}
                                onclick={() => sweepInto(sheet, kind)}>
                                <Icon
                                    icon={kind === 'extrude' ? extrudeIcon : revolveIcon}
                                    class="size-4" />
                                {label(kind)}
                            </button>
                        {/each}
                    {/if}
                    <button
                        type="button"
                        class="btn btn-danger"
                        onclick={() => removeObject(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if target.kind === 'sheet'}
                    {@const sheet = target}
                    {@const plane = space
                        ? profileAxes[sheet.axis]
                        : [sheet.axis === 'x' ? 'z' : 'x']}
                    <section class="grid gap-3">
                        <div class="grid grid-cols-3 gap-3">
                            <label class="flex min-w-0 flex-col gap-1">
                                <span class="label truncate">Across</span>
                                <select
                                    class="control"
                                    value={sheet.axis}
                                    onchange={(event) => {
                                        const axis = event.currentTarget.value as Axis;
                                        attempt(() =>
                                            patch(sheet.id, { axis, profile: reaxis(sheet, axis) })
                                        );
                                    }}>
                                    {#each (space ? ['x', 'y', 'z'] : ['x', 'z']) as Axis[] as axis (axis)}
                                        <option value={axis}>{axis}</option>
                                    {/each}
                                </select>
                            </label>
                            <ExprInput
                                label="At {sheet.axis}"
                                {unit}
                                info={sheet.at}
                                commit={(at) => patch(sheet.id, { at })} />
                            {#if !profileOf}
                                <OptionalExpr
                                    label="Thickness"
                                    {unit}
                                    info={sheet.thickness}
                                    fallback="none"
                                    initial="0.035"
                                    clearLabel="No thickness"
                                    commit={(thickness) =>
                                        patch(sheet.id, { thickness: thickness ?? null })}>
                                    {#snippet help()}
                                        <p>
                                            Lossy metal thinner than its skin depth passes some of a
                                            wave as its sheet conductance σ·t says, so the sheet
                                            needs its thickness.
                                        </p>
                                    {/snippet}
                                </OptionalExpr>
                            {/if}
                        </div>
                        {#if space}
                            {@const [u, v] = profileAxes[sheet.axis]}
                            {@const frame = intoXZ([u, v])}
                            <ShapeFields
                                shape={renameAxes(sheet.profile, frame)}
                                sampled={sheet.sampled ? renameAxes(sheet.sampled, frame) : null}
                                {unit}
                                axes={{ x: u, z: v }}
                                commit={(shape) =>
                                    patch(sheet.id, {
                                        profile: renameAxes(shape, inverse(frame))
                                    })} />
                        {:else if sheet.profile.type === 'box'}
                            {@const box = sheet.profile}
                            <div class="grid grid-cols-2 gap-3">
                                {#each plane as Axis[] as axis (axis)}
                                    {#each ['min', 'max'] as const as corner (corner)}
                                        <ExprInput
                                            label="{axis} {corner === 'min' ? 'from' : 'to'}"
                                            {unit}
                                            info={box[corner][axis] ?? undefined}
                                            commit={(expression) =>
                                                patch(sheet.id, {
                                                    profile: profileWith(
                                                        sheet,
                                                        corner,
                                                        axis,
                                                        expression
                                                    )
                                                })} />
                                    {/each}
                                {/each}
                            </div>
                        {:else}
                            <p class="text-muted text-sm">
                                Its profile is a {sheet.profile.type}, which the API edits.
                            </p>
                        {/if}
                    </section>
                {:else if target.kind === 'board'}
                    {@const board = target}
                    {@const view = boardView(details, board)}
                    {@const failed = boardError(details, board)}
                    <section class="grid gap-3">
                        <div class="flex flex-wrap items-end gap-3">
                            <p class="text-sm">
                                {view?.file_name ?? 'reading the board…'}
                            </p>
                            <button
                                type="button"
                                class="btn btn-sm text-accent hover:bg-hover"
                                title="Read the board's file again, keeping these settings"
                                onclick={() => reimportBoard(board)}>
                                Re-import…
                            </button>
                        </div>
                        {#if failed}
                            <p class="text-danger text-xs">{failed}</p>
                        {/if}
                        {#if boardNotes.length}
                            <ul class="text-muted list-disc pl-5 text-xs">
                                {#each boardNotes as note, k (k)}
                                    <li>{note}</li>
                                {/each}
                            </ul>
                        {/if}
                        {#if view}
                            <div class="grid gap-1">
                                <span class="label">Stackup, top first</span>
                                {#each view.layers as layer (layer.name)}
                                    {@const layerNode = boardChild(details, board, layer.name)}
                                    {#if layerNode?.kind === 'board_layer'}
                                        {@render boardLayerRow(layerNode, layer)}
                                    {/if}
                                {/each}
                            </div>
                            <div class="text-muted flex items-center gap-1 text-xs">
                                {view.footprints.length} footprints
                                <Help title="Pads">
                                    <p>
                                        A port or element anchors to a pad by reference and number ({view.footprints
                                            .flatMap((footprint) => footprint.pads)
                                            .slice(0, 3)
                                            .join(', ') || 'J1.1'}).
                                    </p>
                                    <!-- prettier-ignore -->
                                    <p>
                                        It anchors to the same point on another copper layer with
                                        <code>@</code>, as
                                        <code>J1.1@B.Cu</code>.
                                    </p>
                                </Help>
                            </div>
                        {/if}
                        <BoardParts projectId={store.id} {details} {board} {view} />
                    </section>
                {:else}
                    {@const wire = target}
                    <section class="grid gap-3">
                        <div class="flex items-center gap-1">
                            <button
                                type="button"
                                class="btn btn-ghost"
                                onclick={() => makeTube(wire)}>
                                Make a tube
                            </button>
                            <Help title="Make a tube">
                                <p>
                                    Replaces the wire by an object with a tube of the same points,
                                    radius and material, for a wire too thick for its cells. It
                                    keeps its name, place, transform and tags, and what refers to
                                    it.
                                </p>
                                <p>A wire along the axes gets its corners as points.</p>
                            </Help>
                        </div>
                        <div class="grid grid-cols-3 gap-3">
                            <ExprInput
                                label="Radius"
                                {unit}
                                info={wire.radius}
                                commit={(radius) => patch(wire.id, { radius })}>
                                {#snippet help()}
                                    <p>
                                        Far below the cells, the radius sets the wire's inductance.
                                    </p>
                                {/snippet}
                            </ExprInput>
                            <label class="flex items-center gap-2 self-end pb-1.5 text-sm">
                                <input
                                    type="checkbox"
                                    checked={!!wire.straight}
                                    disabled={!!wire.straight && wire.path.some((p) => p.u)}
                                    title={wire.straight && wire.path.some((p) => p.u)
                                        ? 'Only a straight wire takes stretches: make its stretches points first'
                                        : undefined}
                                    onchange={(event) =>
                                        attempt(() =>
                                            patch(wire.id, {
                                                straight: event.currentTarget.checked
                                            })
                                        )} />
                                Straight
                                <Help title="Straight">
                                    <p>
                                        A straight wire runs straight from each point to the next,
                                        at any angle and off the mesh lines (the 3D FDTD on the
                                        CPU).
                                    </p>
                                </Help>
                            </label>
                        </div>
                        <div class="grid gap-2">
                            <div
                                class="text-muted grid grid-cols-[2rem_1fr_1fr_1fr_2rem_2rem] gap-2 text-xs">
                                <span>#</span>
                                <span>x ({unit})</span>
                                <span>y ({unit})</span>
                                <span>z ({unit})</span>
                                <span></span>
                                <span></span>
                            </div>
                            {#each wire.path as point, k (k)}
                                {@const key = `${wire.id}:${k}`}
                                <div
                                    class="grid grid-cols-[2rem_1fr_1fr_1fr_2rem_2rem] items-center gap-2">
                                    <span
                                        class="text-muted text-xs tabular-nums"
                                        title={point.u
                                            ? `Point ${k} is a stretch: its coordinates are formulas in $u`
                                            : undefined}>
                                        {k}{point.u ? ' ∿' : ''}
                                    </span>
                                    {#each ['x', 'y', 'z'] as const as axis (axis)}
                                        <ExprInput
                                            {unit}
                                            info={point[axis] ?? undefined}
                                            commit={(expression) => {
                                                const path = pathOf(wire);
                                                path[k] = { ...path[k], [axis]: expression };
                                                return patch(wire.id, { path });
                                            }} />
                                    {/each}
                                    <button
                                        type="button"
                                        class={['btn btn-ghost', point.u ? '' : 'text-muted']}
                                        title="Stretch of point {k}"
                                        aria-label="Stretch of point {k}"
                                        aria-expanded={openWirePoint === key}
                                        onclick={() =>
                                            (openWirePoint = openWirePoint === key ? null : key)}>
                                        <Icon icon={ellipsis} />
                                    </button>
                                    <button
                                        type="button"
                                        class="btn btn-ghost text-muted"
                                        title="Remove point {k}"
                                        aria-label="Remove point {k}"
                                        disabled={wire.path.length <= 2}
                                        onclick={() =>
                                            attempt(() =>
                                                patch(wire.id, {
                                                    path: pathOf(wire).filter((_, j) => j !== k)
                                                })
                                            )}>
                                        <Icon icon={minus} />
                                    </button>
                                </div>
                                {#if openWirePoint === key}
                                    <div class="ml-8 grid grid-cols-2 gap-2 border-l pl-3">
                                        <label
                                            class="col-span-2 flex items-center gap-2 text-xs"
                                            title={wire.straight
                                                ? 'A stretch stands for the points at $u along its range, its coordinates formulas in $u'
                                                : 'Only a straight wire takes stretches: one along the axes would make a curve a staircase'}>
                                            <input
                                                type="checkbox"
                                                checked={!!point.u}
                                                disabled={!wire.straight && !point.u}
                                                onchange={() =>
                                                    attempt(() => toggleWireStretch(wire, k))} />
                                            Stretch in $u
                                        </label>
                                        {#if point.u}
                                            {@const setRange =
                                                (key: 'from' | 'to') => (expression: string) => {
                                                    const path = pathOf(wire);
                                                    const u = { ...path[k].u };
                                                    if (expression.trim()) u[key] = expression;
                                                    else delete u[key];
                                                    path[k] = { ...path[k], u };
                                                    return patch(wire.id, { path });
                                                }}
                                            <ExprInput
                                                label="$u from"
                                                info={point.u.from ?? absent}
                                                commit={setRange('from')} />
                                            <ExprInput
                                                label="$u to"
                                                info={point.u.to ?? absent}
                                                commit={setRange('to')} />
                                            <label
                                                class="col-span-2 flex items-center gap-2 text-xs">
                                                Segments
                                                <input
                                                    type="number"
                                                    class="input w-24"
                                                    min="1"
                                                    max="4096"
                                                    value={point.u.segments ?? 32}
                                                    onchange={(event) => {
                                                        const n = Number(event.currentTarget.value);
                                                        if (
                                                            !Number.isInteger(n) ||
                                                            n < 1 ||
                                                            n > 4096
                                                        )
                                                            return;
                                                        const path = pathOf(wire);
                                                        path[k] = {
                                                            ...path[k],
                                                            u: { ...path[k].u, segments: n }
                                                        };
                                                        attempt(() => patch(wire.id, { path }));
                                                    }} />
                                            </label>
                                        {/if}
                                    </div>
                                {/if}
                            {/each}
                        </div>
                        <div>
                            <button
                                type="button"
                                class="btn btn-sm text-accent hover:bg-hover gap-1"
                                onclick={() =>
                                    attempt(() => {
                                        const path = pathOf(wire);
                                        path.push({ ...path[path.length - 1] });
                                        return patch(wire.id, { path });
                                    })}>
                                <Icon icon={plus} class="size-3.5" />
                                Point
                            </button>
                        </div>
                    </section>
                {/if}
                <PlaceFields {details} {target} commit={(fields) => patch(target.id, fields)} />
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    {space}
                    center={null}
                    commit={(transform) => patch(target.id, { transform })} />
            </div>
        {:else if meshNode}
            {@const target = meshNode}
            {@const view = meshView(details, target)}
            {@const failed = meshError(details, target)}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Name
                            <Help title={label(target.kind)}>{@render kindHelp(target.kind)}</Help>
                        </span>
                        <TextCell
                            boxed
                            label="Mesh name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    {@render materialPicker(target.id, target.material, false)}
                    {@render tagsField(target.id, target.tags ?? [])}
                    <button
                        type="button"
                        class="btn btn-danger"
                        onclick={() => removeObject(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                <section class="grid gap-3">
                    <div class="flex flex-wrap items-end gap-3">
                        <p class="text-sm">{meshSummary(view, target, unit)}</p>
                        <button
                            type="button"
                            class="btn btn-sm text-accent hover:bg-hover"
                            title="Read a new file, keeping the material, scale and transform"
                            onclick={() => reimportMesh(target)}>
                            Re-import…
                        </button>
                    </div>
                    {#if failed}
                        <p class="text-danger text-xs">{failed}</p>
                    {/if}
                    {#if meshNotes.length || (view && view.notes.length)}
                        <ul class="text-muted list-disc pl-5 text-xs">
                            {#each [...new Set( [...meshNotes, ...(view?.notes ?? [])] )] as note, k (k)}
                                <li>{note}</li>
                            {/each}
                        </ul>
                    {/if}
                    <div class="grid grid-cols-3 gap-3">
                        <OptionalExpr
                            label="Scale ({unit} per file unit)"
                            info={target.scale}
                            fallback="1"
                            initial="1"
                            clearLabel="Scale 1"
                            commit={(scale) => patch(target.id, { scale: scale ?? null })}>
                            {#snippet help()}
                                <p>
                                    STL has no units: the scale takes the file's numbers to {unit}.
                                </p>
                            {/snippet}
                        </OptionalExpr>
                    </div>
                </section>
                <PlaceFields {details} {target} commit={(fields) => patch(target.id, fields)} />
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    {space}
                    center={null}
                    commit={(transform) => patch(target.id, { transform })} />
            </div>
        {:else if group && drawnBoardOf(details, group)}
            <DrawnBoard {store} board={drawnBoardOf(details, group)!} node={group} {unit} />
        {:else if group && isOfBoard(group)}
            {@const target = group}
            {@const kindName = label(target.kind)}
            {@const view = boardView(details, boardOf(target))}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            {kindName}
                            <Help title={kindName}>{@render kindHelp(target.kind)}</Help>
                        </span>
                        <span class="flex h-8 items-center text-sm">
                            {target.kind === 'board_net' ? target.net || 'no net' : target.name}
                        </span>
                    </div>
                    {@render tagsField(target.id, target.tags ?? [])}
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if target.kind === 'board_layer'}
                    {@const layer = view?.layers.find((layer) => layer.name === target.name)}
                    {#if layer}
                        {@render boardLayerRow(target, layer)}
                    {/if}
                {:else if target.kind === 'board_part'}
                    {@const footprint = view?.footprints.find(
                        (footprint) => footprint.reference === target.name
                    )}
                    {#if footprint}
                        <p class="text-sm">
                            {footprint.value || 'no value'} · pads {footprint.pads.join(', ')}
                        </p>
                    {/if}
                    {@const loads = loadsIn(details, target.id)}
                    {@const element = details.elements.find(
                        (element) => element.parent === target.id && element.name === target.name
                    )}
                    {#if element}
                        {@const state = modelState(element, details.part_models ?? [])}
                        <p class="text-sm">
                            {element.model ? `Part number ${element.model}: ` : 'No part number: '}
                            {state.kind === 'multiport'
                                ? `runs as its maker's ${state.model.ports}-port network${state.state ? `, state ${state.state} · ${state.model.states?.find((s) => s.name === state.state)?.file_name}` : `, ${state.model.file_name}`}.`
                                : state.kind === 'measured'
                                  ? `runs as its maker's measurement, ${state.model.file_name}.`
                                  : state.kind === 'spice'
                                    ? `runs on its maker's SPICE model, ${state.model.file_name}.`
                                    : state.kind === 'own'
                                      ? 'no model, so it runs on the SPICE parameters of its element.'
                                      : state.kind === 'unusable'
                                        ? `its model, ${state.model.file_name}, can't be used: ${state.reason}.`
                                        : 'no model, so it runs on its ideal value.'}
                            The board's Parts list sets part numbers and models.
                        </p>
                        {#if state.kind === 'multiport' && state.state}
                            <label class="flex items-center gap-2 text-sm">
                                <span class="label">State</span>
                                <select
                                    class="control"
                                    value={state.state}
                                    onchange={(event) => {
                                        const name = event.currentTarget.value;
                                        attempt(async () =>
                                            ok(
                                                await api.updateElement(store.id, element.id, {
                                                    state: name
                                                })
                                            )
                                        );
                                    }}>
                                    {#each state.model.states ?? [] as option (option.name)}
                                        <option value={option.name}>
                                            {option.name} · {option.file_name}
                                        </option>
                                    {/each}
                                </select>
                            </label>
                        {/if}
                    {/if}
                    <p class="text-muted text-xs">
                        {loads.length
                            ? `Its element: ${loads.map((load) => load.name).join(', ')}.`
                            : 'No element: diodes, two-pad resistors, inductors and capacitors with a value, and parts of more pads whose model names a pad per port get one.'}
                        Disabling the part takes its element out of the model.
                    </p>
                {/if}
                <p class="text-muted text-xs">
                    The board's import makes this node; re-import keeps whether it is enabled and
                    its tags.
                </p>
            </div>
        {:else if group}
            {@const target = group}
            {@const inside = groupContentBounds(details, target.id)}
            {@const kindName = label(target.kind)}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            {kindName} name
                            <Help title={kindName}>{@render kindHelp(target.kind)}</Help>
                        </span>
                        <TextCell
                            boxed
                            label="{kindName} name"
                            value={target.name}
                            commit={(name) => patch(target.id, { name: name.trim() })} />
                    </div>
                    {#if target.kind === 'boolean'}
                        <label class="flex flex-col gap-1">
                            <span class="label">Operation</span>
                            <select
                                class="control"
                                value={target.operation}
                                onchange={(event) =>
                                    attempt(() =>
                                        patch(target.id, {
                                            operation: event.currentTarget.value as Operation
                                        })
                                    )}>
                                {#each ['union', 'subtract', 'intersect'] as const as operation (operation)}
                                    <option value={operation}>{operationLabels[operation]}</option>
                                {/each}
                            </select>
                        </label>
                        {@render materialPicker(target.id, target.material, true)}
                    {:else if target.kind === 'extrude' || target.kind === 'revolve' || target.kind === 'loft' || target.kind === 'offset' || target.kind === 'shell'}
                        {@render materialPicker(target.id, target.material, true)}
                    {/if}
                    {@render tagsField(target.id, target.tags ?? [])}
                    <button
                        type="button"
                        class="btn btn-danger"
                        onclick={() => removeGroup(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}
                {#if target.kind === 'extrude' || target.kind === 'revolve'}
                    {@render sweepFields(target)}
                {/if}
                {#if target.kind === 'loft'}
                    {@render loftFields(target)}
                {/if}
                {#if target.kind === 'offset' || target.kind === 'shell'}
                    {@render wrapFields(target)}
                {/if}
                {#if target.kind === 'boolean' && space}
                    <BooleanBevels
                        {details}
                        {target}
                        {unit}
                        commit={(bevels) => attempt(() => patch(target.id, { bevels }))} />
                {/if}
                <PlaceFields {details} {target} commit={(fields) => patch(target.id, fields)} />
                <TransformFields
                    transform={target.transform}
                    {unit}
                    {flat}
                    {space}
                    center={space ? null : inside && middle(inside)}
                    commit={(transform) => patch(target.id, { transform })} />
                {@render boxInfo(target.id)}
                {#if target.kind === 'array' || target.kind === 'mirror' || target.kind === 'polar' || target.kind === 'symmetric'}
                    <CopyFields
                        node={target}
                        {unit}
                        dimension={details.domain.dimension}
                        masks={details.masks.map((mask) => mask.name)}
                        {store}
                        commit={(fields) => patch(target.id, fields)} />
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a {noun}, a group or a boolean, or create one.</p>
        {/if}
    </div>
</div>

<svelte:window onkeydown={deleteKey} />
