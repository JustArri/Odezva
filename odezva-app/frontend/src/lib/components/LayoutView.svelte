<script lang="ts">
    import Icon from '@iconify/svelte';
    import scan from '@iconify-icons/lucide/scan';
    import box from '@iconify-icons/lucide/box';
    import pointerIcon from '@iconify-icons/lucide/mouse-pointer-2';
    import spline from '@iconify-icons/lucide/spline';
    import pentagon from '@iconify-icons/lucide/pentagon';
    import bucket from '@iconify-icons/lucide/paint-bucket';
    import circleDot from '@iconify-icons/lucide/circle-dot';
    import fence from '@iconify-icons/lucide/fence';
    import cpu from '@iconify-icons/lucide/cpu';
    import plus from '@iconify-icons/lucide/plus';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import { boardError, boardView, loadBoards } from '$lib/boards.svelte';
    import { loadsOf, symbolColor } from '$lib/loadSymbols';
    import { withPlacedLoads } from '$lib/anchors';
    import { shownDevices } from '$lib/hiddenDevices';
    import { nodeMaps } from '$lib/conductors';
    import { inverse3 } from '$lib/copies';
    import { apply3 } from '$lib/solids';
    import { constant } from '$lib/geometry';
    import { drawnBoardOf, isDrawnBoard, type BoardInfo } from '$lib/boards';
    import { select, selectedGroup, selectedId, selectGroup } from '$lib/selection';
    import { toSource } from '$lib/source';
    import { isWithin } from '$lib/tree';
    import { ui } from '$lib/state/ui.svelte';
    import { setViewSwitch } from '$lib/state/sharedView.svelte';
    import { lengthUnits } from '$lib/units';
    import {
        area,
        inside,
        isNumber,
        lineDistance,
        literal,
        openEnds,
        snap,
        targets,
        type Pt,
        type Snap
    } from '$lib/layout';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type {
        Anchor,
        ExprInfo,
        PointExprInfo,
        NodePatch,
        NodeInfo,
        NodeInput,
        PointString,
        ShapeString
    } from '$lib/generated/editor/models';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);

    /** Selects a node as the tree does: the board itself, or one in it as a group. */
    const choose = (id: number | null) => {
        const entry = details.geometry.find((e) => e.id === id);
        return id == null || entry?.kind === 'board'
            ? select(store.id, 'geometry', id)
            : selectGroup(store.id, id);
    };
    const unit = $derived(lengthUnits[details.units.length]);
    const chosenId = $derived(selectedGroup() ?? selectedId());
    const chosen = $derived(details.geometry.find((entry) => entry.id === chosenId) ?? null);

    /** The board drawn: the one the selection is in, else the first. */
    const board = $derived(
        (chosen && drawnBoardOf(details, chosen)) ??
            (details.geometry.find(isDrawnBoard) as BoardInfo | undefined) ??
            null
    );
    $effect(() => loadBoards(details));
    const view = $derived(board ? boardView(details, board) : null);

    const childrenOf = (id: number) =>
        details.geometry.filter((entry) => entry.parent === id).sort((a, b) => a.index - b.index);
    const hiddenNodes = $derived(ui.hidden(store.id));
    const hidden = (id: number | null | undefined) =>
        id != null && hiddenNodes.some((node) => isWithin(details, id, node));
    /** Whether a node or one it is in is disabled: drawn faint, as it is left out. */
    const disabled = (id: number | null | undefined) =>
        id != null &&
        details.geometry.some((node) => !node.enabled && isWithin(details, id, node.id));

    /** The board's layer nodes, top first, and its copper layers' names. */
    const layerNodes = $derived(
        board ? childrenOf(board.id).filter((e) => e.kind === 'board_layer') : []
    );
    const copperNames = $derived(
        layerNodes.filter((e) => e.kind === 'board_layer' && e.copper).map((e) => e.name)
    );
    let layerChoice = $state<string | null>(null);
    const layer = $derived(
        layerChoice && copperNames.includes(layerChoice) ? layerChoice : (copperNames[0] ?? null)
    );
    const layerNode = $derived(layerNodes.find((e) => e.name === layer) ?? null);
    const layerZ = $derived(view?.layers.find((l) => l.name === layer)?.top ?? 0);
    const shownLayers = $derived(
        new Set(layerNodes.filter((e) => !hidden(e.id)).map((e) => e.name))
    );

    /** The nets of the current layer, and the one drawn in. */
    const nets = $derived(
        layerNode ? childrenOf(layerNode.id).filter((e) => e.kind === 'board_net') : []
    );
    let netChoice = $state<number | null>(null);
    const net = $derived(nets.find((n) => n.id === netChoice) ?? nets[0] ?? null);
    const netName = $derived(net && net.kind === 'board_net' ? net.net : null);
    $effect(() => {
        // Selecting copper makes its layer and net the current ones.
        if (!chosen || !board) return;
        for (let at: NodeInfo | undefined = chosen, depth = 0; at && depth < 8; depth++) {
            if (at.kind === 'board_net' && layerNodes.some((l) => l.id === at!.parent)) {
                layerChoice = layerNodes.find((l) => l.id === at!.parent)!.name;
                netChoice = at.id;
                return;
            }
            const parent: number | null | undefined = at.parent;
            at = details.geometry.find((entry) => entry.id === parent);
        }
    });

    type Tool = 'select' | 'trace' | 'polygon' | 'zone' | 'via' | 'fence' | 'part';
    let tool = $state<Tool>('select');
    const tools: { id: Tool; icon: typeof pointerIcon; label: string; key: string }[] = [
        { id: 'select', icon: pointerIcon, label: 'Select and drag points', key: 'Escape' },
        {
            id: 'trace',
            icon: spline,
            label: 'Trace: click its points, click the last twice (or Enter) to end',
            key: 't'
        },
        {
            id: 'polygon',
            icon: pentagon,
            label: 'Copper polygon: click its corners, click the last twice to close',
            key: 'p'
        },
        {
            id: 'zone',
            icon: bucket,
            label: 'Zone: click its outline’s corners, or fill the whole board',
            key: 'z'
        },
        { id: 'via', icon: circleDot, label: 'Via: click where it goes', key: 'v' },
        { id: 'fence', icon: fence, label: 'Via fence: click the trace it runs along', key: 'f' },
        { id: 'part', icon: cpu, label: 'Part: click where it goes', key: 'c' }
    ];
    let width = $state('1');
    let grid = $state(0.5);
    let pkg = $state('0402');
    /** The reference letter of the parts placed: R, C, L, or U for others. */
    let partLetter = $state('R');
    /** A new net's name while it is typed, else null. */
    let newNet = $state<string | null>(null);

    function addNet() {
        const name = newNet?.trim();
        newNet = null;
        if (!name || !layerNode) return;
        const parent = layerNode.id;
        return attempt(async () => {
            netChoice = await edits.nodes.create(store, {
                kind: 'board_net',
                name,
                net: name,
                parent
            } as NodeInput);
        });
    }
    /** The chip sizes, then the project's footprint files. */
    const packages = $derived([
        '0201',
        '0402',
        '0603',
        '0805',
        '1206',
        ...details.footprints.map((f) => f.name)
    ]);
    let error = $state<string | null>(null);

    async function attempt(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    // The view: a center and a scale, pixels per unit, y up.
    let w = $state(800);
    let h = $state(600);
    let center = $state<Pt>([0, 0]);
    let scale = $state(10);
    let fitted = $state<string | null>(null);

    function fit() {
        const rings = view?.outline ?? [];
        const xs = rings.flat().map((p) => p[0]);
        const ys = rings.flat().map((p) => p[1]);
        if (!xs.length) return;
        const [x0, x1, y0, y1] = [
            Math.min(...xs),
            Math.max(...xs),
            Math.min(...ys),
            Math.max(...ys)
        ];
        center = [(x0 + x1) / 2, (y0 + y1) / 2];
        scale = 0.9 * Math.min(w / Math.max(x1 - x0, 1e-9), h / Math.max(y1 - y0, 1e-9));
    }
    $effect(() => {
        const key = board ? `${store.id}/${board.id}` : null;
        if (view && key !== fitted && w > 0) {
            fitted = key;
            fit();
        }
    });

    const sx = (x: number) => (x - center[0]) * scale + w / 2;
    const sy = (y: number) => h / 2 - (y - center[1]) * scale;
    const world = (px: number, py: number): Pt => [
        (px - w / 2) / scale + center[0],
        (h / 2 - py) / scale + center[1]
    ];
    const ring = (points: number[][]) => points.map((p) => `${sx(p[0])},${sy(p[1])}`).join(' ');

    const colors = ['#d9483b', '#3b74d9', '#c9a227', '#3fae6a', '#a35bd6', '#d97a3b'];
    const colorOf = (name: string) =>
        colors[Math.max(copperNames.indexOf(name), 0) % colors.length];

    /** Copper to draw: other shown layers dimmed under the current one. */
    const pieces = $derived(
        (view?.copper ?? [])
            .filter((piece) => shownLayers.has(piece.layer) && !hidden(piece.node))
            .sort(
                (a, b) =>
                    Number(a.layer === layer) - Number(b.layer === layer) ||
                    Number(isFill(b.node)) - Number(isFill(a.node))
            )
    );
    const isFill = (node: number | null | undefined) =>
        details.geometry.find((e) => e.id === node)?.kind === 'zone';
    const picked = (node: number | null | undefined) =>
        node != null && chosenId != null && isWithin(details, node, chosenId);

    const anchoredEnd = (node: number, end: 'start' | 'end') => {
        const entry = details.geometry.find((e) => e.id === node);
        return entry?.kind === 'copper' && entry[end] != null;
    };
    // Shorts and gaps under the clearance whose copper is shown.
    /**
     * The elements and discrete sources and ports, each copy a path in the
     * board's frame with its ends, middle and color.
     */
    const loads = $derived.by(() => {
        const map = board ? nodeMaps(details, board)[0] : undefined;
        const local = map ? inverse3(map) : null;
        if (!board || !local) return [];
        const value = (info: ExprInfo | null | undefined) => (info ? constant(info.value) : null);
        const at = (p: PointExprInfo | null | undefined) => {
            const xyz = [p?.x, p?.y, p?.z].map(value);
            return xyz.every((c) => c != null) ? (xyz as [number, number, number]) : null;
        };
        return loadsOf(shownDevices(withPlacedLoads(details), true)).flatMap((load, k) => {
            const [a, b] = [at(load.position), at(load.end)];
            if (!a || !b) return [];
            // The 3D glyphs' dark colors don't read on the dark board.
            const color =
                load.section === 'elements'
                    ? `#${Number(symbolColor(load.kind)).toString(16).padStart(6, '0')}`
                    : '#e879f9';
            return load.copies.map((copy, c) => {
                const [p, q] = [a, b].map((point) => apply3(local, apply3(copy, point)));
                return { key: `${k}/${c}`, name: load.name, a: p, b: q, color };
            });
        });
    });
    const clashes = $derived((view?.drawn?.warnings ?? []).filter((w) => !hidden(w.node)));
    const flagged = $derived(
        view ? openEnds(view, anchoredEnd).filter((end) => !hidden(end.node)) : []
    );
    const snapTargets = $derived(view && board ? targets(view, board.id, layerZ) : []);

    /** The largest clearance a zone of another net on this layer keeps. */
    const clearance = $derived.by(() => {
        let most = 0;
        for (const other of nets)
            if (other.id !== net?.id)
                for (const child of childrenOf(other.id))
                    if (
                        child.kind === 'zone' &&
                        child.enabled &&
                        child.clearance.value.kind === 'value'
                    )
                        most = Math.max(most, child.clearance.value.value);
        return most;
    });

    // Drawing: the points clicked so far, where the pointer snaps now.
    let drawing = $state<Snap[]>([]);
    let hover = $state<Snap | null>(null);
    const widthValue = $derived(Number.isFinite(Number(width)) ? Number(width) : 1);

    function fresh(base: string, id: number) {
        const taken = new Set(childrenOf(id).map((entry) => entry.name));
        if (!taken.has(base)) return base;
        for (let n = 2; ; n++) if (!taken.has(`${base}${n}`)) return `${base}${n}`;
    }

    const point = (s: Snap): PointString => ({ x: literal(s.at[0]), y: literal(s.at[1]) });

    async function create(parent: number, input: NodeInput) {
        const id = await edits.nodes.create(store, { ...input, parent });
        await choose(id);
        return id;
    }

    /** The board's group named `kind`, made when it has none. */
    async function group(kind: 'board_vias' | 'board_parts', name: string) {
        const found = childrenOf(board!.id).find((e) => e.kind === kind);
        if (found) return found.id;
        return edits.nodes.create(store, { kind, name, parent: board!.id } as NodeInput);
    }

    /** The vias' net of the current net's name, made when there is none. */
    async function viasNet() {
        const vias = await group('board_vias', 'vias');
        const found = childrenOf(vias).find((e) => e.kind === 'board_net' && e.net === netName);
        if (found) return found.id;
        return edits.nodes.create(store, {
            kind: 'board_net',
            name: netName!,
            net: netName!,
            parent: vias
        } as NodeInput);
    }

    function finish() {
        const points = drawing;
        drawing = [];
        if (!net || !board) return;
        if (tool === 'trace' && points.length >= 2) {
            const [first, last] = [points[0], points[points.length - 1]];
            const shape: ShapeString = {
                type: 'path',
                width,
                points: points.map((s, k) =>
                    (k === 0 && first.anchor) || (k === points.length - 1 && last.anchor)
                        ? { x: '0', y: '0' }
                        : point(s)
                )
            };
            return attempt(() =>
                create(net.id, {
                    kind: 'copper',
                    name: fresh('trace', net.id),
                    shape,
                    ...(first.anchor ? { start: first.anchor } : {}),
                    ...(last.anchor ? { end: last.anchor } : {})
                } as NodeInput)
            );
        }
        if ((tool === 'polygon' || tool === 'zone') && points.length >= 3) {
            const shape: ShapeString = { type: 'polygon', points: points.map(point) };
            return attempt(() =>
                tool === 'zone'
                    ? create(net.id, {
                          kind: 'zone',
                          name: fresh('zone', net.id),
                          outline: shape,
                          clearance: '0.3'
                      } as NodeInput)
                    : create(net.id, {
                          kind: 'copper',
                          name: fresh('copper', net.id),
                          shape
                      } as NodeInput)
            );
        }
    }

    const wholeBoardZone = () =>
        net &&
        attempt(() =>
            create(net.id, {
                kind: 'zone',
                name: fresh('zone', net.id),
                clearance: '0.3'
            } as NodeInput)
        );

    function place(s: Snap) {
        if (!board || !layer) return;
        const position: PointString = s.anchor ? { x: '0', y: '0', anchor: s.anchor } : point(s);
        if (tool === 'via' && netName)
            return attempt(async () => {
                const parent = await viasNet();
                await create(parent, {
                    kind: 'via',
                    name: fresh('via', parent),
                    position,
                    drill: '0.3',
                    size: '0.6',
                    from: copperNames[0],
                    to: copperNames[copperNames.length - 1]
                } as NodeInput);
            });
        if (tool === 'part')
            return attempt(async () => {
                const parent = await group('board_parts', 'parts');
                const taken = new Set(childrenOf(parent).map((e) => e.name));
                let n = 1;
                while (taken.has(`${partLetter}${n}`)) n++;
                await create(parent, {
                    kind: 'board_part',
                    name: `${partLetter}${n}`,
                    footprint: { package: pkg, layer, position, pads: {} }
                } as NodeInput);
            });
        if (tool === 'fence' && netName) {
            const along = (view?.drawn?.paths ?? [])
                .filter((path) => path.layer === layer)
                .map((path) => ({ path, d: lineDistance(path.points, s.at) }))
                .sort((a, b) => a.d - b.d)[0];
            if (!along || along.d > along.path.width / 2 + 8 / scale) {
                error = 'Click on a trace of this layer: a fence runs along one.';
                return;
            }
            return attempt(async () => {
                const parent = await viasNet();
                await create(parent, {
                    kind: 'via_fence',
                    name: fresh('fence', parent),
                    along: along.path.node,
                    pitch: '1.5',
                    offset: '1.5',
                    drill: '0.3',
                    size: '0.6',
                    from: copperNames[0],
                    to: copperNames[copperNames.length - 1]
                } as NodeInput);
            });
        }
    }

    // Dragging a point of the selected copper or zone, when it is a number.
    type Handle = { node: number; field: 'shape' | 'outline'; k: number; at: Pt; free: boolean };
    const handles = $derived.by((): Handle[] => {
        if (!chosen || (chosen.kind !== 'copper' && chosen.kind !== 'zone')) return [];
        const shape = chosen.kind === 'copper' ? chosen.shape : chosen.outline;
        if (!shape || (shape.type !== 'path' && shape.type !== 'polygon')) return [];
        const field = chosen.kind === 'copper' ? 'shape' : 'outline';
        const path = view?.drawn?.paths.find((p) => p.node === chosen.id);
        return shape.points.map((p, k) => {
            const ends = chosen.kind === 'copper' && shape.type === 'path';
            const anchored =
                (ends && k === 0 && chosen.start != null) ||
                (ends && k === shape.points.length - 1 && chosen.end != null);
            const own: Pt = [
                p.x?.value.kind === 'value' ? p.x.value.value : NaN,
                p.y?.value.kind === 'value' ? p.y.value.value : NaN
            ];
            // A path's ends sit where they resolve, anchors included.
            const resolved =
                path && (k === 0 || k === shape.points.length - 1)
                    ? (path.points[k === 0 ? 0 : path.points.length - 1] as Pt)
                    : own;
            return {
                node: chosen.id,
                field,
                k,
                at: resolved,
                free: !anchored && isNumber(p.x?.expression) && isNumber(p.y?.expression)
            };
        });
    });
    let drag = $state<{ handle: Handle; at: Pt; anchor: Anchor | null } | null>(null);

    /** Whether a handle is a path's first or last point, which may anchor. */
    const isEnd = (handle: Handle) => {
        const entry = details.geometry.find((e) => e.id === handle.node);
        return (
            entry?.kind === 'copper' &&
            entry.shape?.type === 'path' &&
            (handle.k === 0 || handle.k === entry.shape.points.length - 1)
        );
    };

    /** Where a dragged point snaps: a path's end to anchors on its layer, but its own. */
    function dragSnap(handle: Handle, p: Pt) {
        if (!isEnd(handle) || !view || !board) return { ...snap(p, [], 0, grid), anchor: null };
        const own = view.drawn?.paths.find((path) => path.node === handle.node)?.layer;
        const z = view.layers.find((l) => l.name === own)?.top ?? layerZ;
        const found = targets(view, board.id, z).filter((t) => t.anchor.node !== handle.node);
        const s = snap(p, found, 8 / scale, grid);
        return { at: s.at, anchor: s.anchor };
    }
    let pan = $state<{ from: Pt; center: Pt } | null>(null);

    function pointer(event: PointerEvent): Pt {
        const rect = (event.currentTarget as Element).getBoundingClientRect();
        return [event.clientX - rect.left, event.clientY - rect.top];
    }

    function down(event: PointerEvent) {
        const [px, py] = pointer(event);
        (event.currentTarget as Element).setPointerCapture(event.pointerId);
        if (event.button !== 0 || (tool === 'select' && !hitHandle(px, py) && !hitCopper(px, py))) {
            pan = { from: [px, py], center };
            return;
        }
        if (tool === 'select') {
            const handle = hitHandle(px, py);
            if (handle) {
                if (handle.free) drag = { handle, at: handle.at, anchor: null };
                else error = 'This point is a formula or an anchor: change it in the form.';
                return;
            }
            const node = hitCopper(px, py);
            if (node != null) choose(node);
        }
    }

    function hitHandle(px: number, py: number) {
        return handles.find(
            (handle) => Math.hypot(sx(handle.at[0]) - px, sy(handle.at[1]) - py) <= 6
        );
    }

    function hitCopper(px: number, py: number) {
        const p = world(px, py);
        // The smallest piece under the pointer: a trace before the fill around it.
        const hits = pieces.filter((piece) => piece.layer === layer && inside(piece.outline, p));
        hits.sort((a, b) => Math.abs(area(a.outline)) - Math.abs(area(b.outline)));
        return hits[0]?.node ?? null;
    }

    function move(event: PointerEvent) {
        const [px, py] = pointer(event);
        if (pan) {
            center = [
                pan.center[0] - (px - pan.from[0]) / scale,
                pan.center[1] + (py - pan.from[1]) / scale
            ];
            return;
        }
        const s = snap(world(px, py), snapTargets, 8 / scale, grid);
        if (drag) {
            const { at, anchor } = dragSnap(drag.handle, world(px, py));
            drag = { ...drag, at, anchor };
            hover = anchor ? { at, anchor, label: null } : null;
            return;
        }
        hover = tool === 'select' ? null : s;
    }

    function up(event: PointerEvent) {
        const [px, py] = pointer(event);
        if (pan) {
            const moved = Math.hypot(px - pan.from[0], py - pan.from[1]) > 3;
            pan = null;
            if (moved || event.button !== 0) return;
            if (tool === 'select') return choose(board?.id ?? null);
        }
        if (drag) {
            const { handle, at, anchor } = drag;
            drag = null;
            hover = null;
            const entry = details.geometry.find((e) => e.id === handle.node);
            if (!entry || (entry.kind !== 'copper' && entry.kind !== 'zone')) return;
            const info = entry.kind === 'copper' ? entry.shape : entry.outline;
            if (!info) return;
            const shape = toSource(info) as ShapeString;
            if (shape.type !== 'path' && shape.type !== 'polygon') return;
            const points = [...shape.points];
            // An end dropped on a pad or another end follows it.
            if (anchor && entry.kind === 'copper') {
                points[handle.k] = { ...points[handle.k], x: '0', y: '0' };
                const end = handle.k === 0 ? 'start' : 'end';
                return attempt(() =>
                    edits.nodes.update(store, handle.node, {
                        shape: { ...shape, points },
                        [end]: anchor
                    } as NodePatch)
                );
            }
            points[handle.k] = { ...points[handle.k], x: literal(at[0]), y: literal(at[1]) };
            return attempt(() =>
                edits.nodes.update(store, handle.node, { [handle.field]: { ...shape, points } })
            );
        }
        if (event.button !== 0 || tool === 'select') return;
        const s = snap(world(px, py), snapTargets, 8 / scale, grid);
        if (tool === 'trace' || tool === 'polygon' || tool === 'zone') {
            const last = drawing[drawing.length - 1];
            if (last && Math.hypot(last.at[0] - s.at[0], last.at[1] - s.at[1]) < 1e-9)
                return finish();
            drawing = [...drawing, s];
            return;
        }
        place(s);
    }

    function wheel(event: WheelEvent) {
        event.preventDefault();
        const [px, py] = pointer(event as unknown as PointerEvent);
        const before = world(px, py);
        scale *= Math.exp(-event.deltaY * 0.0015);
        const after = world(px, py);
        center = [center[0] + before[0] - after[0], center[1] + before[1] - after[1]];
    }

    function keydown(event: KeyboardEvent) {
        const target = event.target as HTMLElement | null;
        if (target && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) return;
        if (event.key === 'Escape') {
            // Cancelling a drawing or a tool keeps the selection.
            if (drawing.length || tool !== 'select') event.stopImmediatePropagation();
            if (drawing.length) drawing = [];
            else tool = 'select';
        } else if (event.key === 'Enter') finish();
        else if (event.key === 'Backspace' && drawing.length) drawing = drawing.slice(0, -1);
        else {
            const found = tools.find((t) => t.key === event.key);
            if (found && !event.ctrlKey && !event.metaKey) {
                drawing = [];
                tool = found.id;
            }
        }
    }

    const ghost = $derived(hover && drawing.length ? [...drawing.map((s) => s.at), hover.at] : []);
    const gridLines = $derived.by(() => {
        if (grid <= 0 || grid * scale < 6) return [];
        const [x0, y1] = world(0, 0);
        const [x1, y0] = world(w, h);
        const lines: { x?: number; y?: number }[] = [];
        for (let x = Math.ceil(x0 / grid) * grid; x <= x1; x += grid) lines.push({ x });
        for (let y = Math.ceil(y0 / grid) * grid; y <= y1; y += grid) lines.push({ y });
        return lines.length > 600 ? [] : lines;
    });
    const anchorLabel = (anchor: Anchor) => {
        const node = details.geometry.find((e) => e.id === anchor.node);
        return node?.kind === 'board'
            ? anchor.at
            : `${node?.name ?? anchor.node} ${anchor.at ?? ''}`;
    };
</script>

<div class="relative flex min-h-0 min-w-0 flex-1 flex-col">
    <div
        class="border-line bg-panel flex h-9 shrink-0 items-center gap-1 overflow-x-auto border-b px-2 text-xs whitespace-nowrap">
        {#each tools as t (t.id)}
            <button
                type="button"
                class={[
                    'btn btn-ghost btn-sm size-7 px-0',
                    tool === t.id && 'text-accent bg-accent-soft'
                ]}
                title="{t.label} ({t.key === 'Escape' ? 'Esc' : t.key.toUpperCase()})"
                aria-label={t.label}
                aria-pressed={tool === t.id}
                disabled={!board || (t.id !== 'select' && !net && t.id !== 'part')}
                onclick={() => {
                    drawing = [];
                    tool = t.id;
                }}>
                <Icon icon={t.icon} class="size-3.5" />
            </button>
        {/each}
        <span class="bg-line mx-1 h-5 w-px"></span>
        <label class="flex items-center gap-1">
            Layer
            <select
                class="input input-sm"
                value={layer}
                onchange={(e) => (layerChoice = e.currentTarget.value)}>
                {#each copperNames as name (name)}
                    <option value={name}>{name}</option>
                {/each}
            </select>
        </label>
        <label class="flex items-center gap-1">
            Net
            <select
                class="input input-sm"
                value={net?.id ?? ''}
                disabled={!nets.length}
                title={nets.length ? '' : 'Add a net to this layer in the tree first'}
                onchange={(e) => (netChoice = Number(e.currentTarget.value))}>
                {#each nets as n (n.id)}
                    <option value={n.id}>{n.name}</option>
                {/each}
            </select>
        </label>
        {#if newNet == null}
            <button
                type="button"
                class="btn btn-ghost btn-sm size-7 px-0"
                title="Add a net to this layer"
                aria-label="New net"
                disabled={!layerNode}
                onclick={() => (newNet = '')}>
                <Icon icon={plus} class="size-3.5" />
            </button>
        {:else}
            <!-- svelte-ignore a11y_autofocus -->
            <input
                class="input input-sm w-28"
                placeholder="Net name"
                aria-label="New net's name"
                autofocus
                bind:value={newNet}
                onkeydown={(e) => {
                    e.stopPropagation();
                    if (e.key === 'Enter') addNet();
                    if (e.key === 'Escape') newNet = null;
                }}
                onblur={() => addNet()} />
        {/if}
        {#if tool === 'trace'}
            <label
                class="flex items-center gap-1"
                title="A number or a formula: microstrip_w(50, h, er)">
                Width
                <input
                    class="input input-sm w-44 font-mono"
                    bind:value={width}
                    aria-label="Trace width" />
            </label>
        {:else if tool === 'zone'}
            <button type="button" class="btn btn-sm" disabled={!net} onclick={wholeBoardZone}>
                Fill the whole board
            </button>
        {:else if tool === 'part'}
            <label class="flex items-center gap-1">
                Part
                <select class="input input-sm" bind:value={partLetter}>
                    <option value="R">Resistor (R)</option>
                    <option value="C">Capacitor (C)</option>
                    <option value="L">Inductor (L)</option>
                    <option value="U">Other (U)</option>
                </select>
            </label>
            <label class="flex items-center gap-1">
                Package
                <select class="input input-sm" bind:value={pkg}>
                    {#each packages as p (p)}
                        <option value={p}>{p}</option>
                    {/each}
                </select>
            </label>
        {/if}
        <label
            class="ml-auto flex items-center gap-1"
            title="Points snap to it, and to anchors within 8 pixels">
            Grid
            <input
                class="input input-sm w-16"
                type="number"
                min="0"
                step="0.05"
                bind:value={grid}
                aria-label="Grid step" />
            {unit}
        </label>
    </div>

    <div class="relative min-h-0 flex-1" bind:clientWidth={w} bind:clientHeight={h}>
        <svg
            class="absolute inset-0 size-full touch-none select-none"
            role="application"
            aria-label="Layout of the board"
            onpointerdown={down}
            onpointermove={move}
            onpointerup={up}
            onpointerleave={() => (hover = null)}
            onwheel={wheel}
            oncontextmenu={(e) => e.preventDefault()}
            style:cursor={tool === 'select' ? (pan ? 'grabbing' : 'default') : 'crosshair'}>
            {#each gridLines as line, k (k)}
                {#if line.x != null}
                    <line
                        x1={sx(line.x)}
                        x2={sx(line.x)}
                        y1="0"
                        y2={h}
                        class="stroke-line"
                        stroke-width="0.5" />
                {:else if line.y != null}
                    <line
                        x1="0"
                        x2={w}
                        y1={sy(line.y)}
                        y2={sy(line.y)}
                        class="stroke-line"
                        stroke-width="0.5" />
                {/if}
            {/each}
            {#each view?.outline ?? [] as points, k (k)}
                <polygon
                    points={ring(points)}
                    fill={k === 0 ? 'rgba(46, 125, 50, 0.12)' : 'var(--color-bg, #fff)'}
                    stroke="#7a8b6f"
                    stroke-width="1" />
            {/each}
            {#each pieces as piece, k (k)}
                {@const current = piece.layer === layer}
                {@const fill = isFill(piece.node)}
                <polygon
                    points={ring(piece.outline)}
                    fill={picked(piece.node)
                        ? 'var(--color-accent, #2563eb)'
                        : colorOf(piece.layer)}
                    fill-opacity={(current ? (fill ? 0.38 : 0.85) : fill ? 0.1 : 0.25) *
                        (picked(piece.node) ? 0.9 : 1) *
                        (disabled(piece.node) ? 0.25 : 1)} />
            {/each}
            {#each view?.barrels ?? [] as barrel, k (k)}
                {#if !hidden(barrel.node)}
                    <circle
                        cx={sx(barrel.at[0])}
                        cy={sy(barrel.at[1])}
                        r={Math.max(barrel.radius * scale, 1)}
                        fill="#222"
                        fill-opacity={disabled(barrel.node) ? 0.25 : 1}
                        stroke={picked(barrel.node) ? 'var(--color-accent, #2563eb)' : 'none'}
                        stroke-width="2" />
                {/if}
            {/each}
            {#if clearance > 0 && chosen?.kind === 'copper'}
                {#each view?.drawn?.paths.filter((p) => p.node === chosen.id) ?? [] as path, k (k)}
                    <polyline
                        points={ring(path.points)}
                        fill="none"
                        stroke="#f59e0b"
                        stroke-opacity="0.25"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        stroke-width={(path.width + 2 * clearance) * scale} />
                {/each}
            {/if}
            {#if ghost.length}
                {#if tool === 'trace'}
                    {#if clearance > 0}
                        <polyline
                            points={ring(ghost)}
                            fill="none"
                            stroke="#f59e0b"
                            stroke-opacity="0.25"
                            stroke-linecap="round"
                            stroke-linejoin="round"
                            stroke-width={(widthValue + 2 * clearance) * scale} />
                    {/if}
                    <polyline
                        points={ring(ghost)}
                        fill="none"
                        stroke={layer ? colorOf(layer) : '#d9483b'}
                        stroke-opacity="0.6"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        stroke-width={Math.max(widthValue * scale, 1)} />
                {:else}
                    <polygon
                        points={ring(ghost)}
                        fill={tool === 'zone' ? 'none' : layer ? colorOf(layer) : '#d9483b'}
                        fill-opacity="0.4"
                        stroke={layer ? colorOf(layer) : '#d9483b'}
                        stroke-dasharray={tool === 'zone' ? '4 3' : 'none'}
                        stroke-width="1.5" />
                {/if}
            {/if}
            {#each flagged as end (`${end.node}/${end.end}`)}
                <circle
                    cx={sx(end.at[0])}
                    cy={sy(end.at[1])}
                    r="6"
                    fill="none"
                    stroke={end.kind === 'open' ? '#dc2626' : '#f59e0b'}
                    stroke-width="2">
                    <title>
                        {end.kind === 'open'
                            ? 'This end touches nothing'
                            : 'This end lies on copper of its net without an anchor: it won’t follow it'}
                    </title>
                </circle>
            {/each}
            {#each loads as load (load.key)}
                {@const [x0, y0, x1, y1] = [
                    sx(load.a[0]),
                    sy(load.a[1]),
                    sx(load.b[0]),
                    sy(load.b[1])
                ]}
                <g class="pointer-events-none" stroke={load.color} fill={load.color}>
                    <line x1={x0} y1={y0} x2={x1} y2={y1} stroke-width="2" />
                    <circle cx={x0} cy={y0} r="2.5" />
                    <circle cx={x1} cy={y1} r="2.5" />
                    <text
                        x={(x0 + x1) / 2}
                        y={(y0 + y1) / 2 - 6}
                        stroke="none"
                        font-size="10"
                        text-anchor="middle">
                        {load.name}
                    </text>
                </g>
            {/each}
            {#each clashes as clash, k (k)}
                {@const [x, y] = [sx(clash.at[0]), sy(clash.at[1])]}
                {@const d = `M ${x - 6} ${y - 6} L ${x + 6} ${y + 6} M ${x - 6} ${y + 6} L ${x + 6} ${y - 6}`}
                <g stroke-linecap="round">
                    <title>{clash.message}</title>
                    <!-- A dark halo keeps it seen on copper of its own color. -->
                    <path {d} stroke="#0b0f14" stroke-width="5.5" />
                    <path {d} stroke={clash.short ? '#ef4444' : '#f59e0b'} stroke-width="2.5" />
                </g>
            {/each}
            {#each handles as handle (handle.k)}
                {@const at = drag?.handle.k === handle.k ? drag.at : handle.at}
                <rect
                    x={sx(at[0]) - 4}
                    y={sy(at[1]) - 4}
                    width="8"
                    height="8"
                    fill={handle.free ? '#fff' : '#9ca3af'}
                    stroke="var(--color-accent, #2563eb)"
                    stroke-width="1.5">
                    <title>
                        {handle.free
                            ? 'Drag to move'
                            : 'A formula or an anchor: change it in the form'}
                    </title>
                </rect>
            {/each}
            {#if hover}
                <circle
                    cx={sx(hover.at[0])}
                    cy={sy(hover.at[1])}
                    r={hover.anchor ? 5 : 3}
                    fill={hover.anchor ? 'none' : 'currentColor'}
                    stroke="var(--color-accent, #2563eb)"
                    stroke-width="1.5" />
            {/if}
        </svg>

        {#if !board}
            <p
                class="text-muted pointer-events-none absolute inset-x-0 top-1/2 text-center text-xs">
                No drawn board: add one with Draw a board in the tree.
            </p>
        {:else if !view}
            <p
                class="text-muted pointer-events-none absolute inset-x-0 top-1/2 text-center text-xs">
                {boardError(details, board) ?? 'Drawing the board…'}
            </p>
        {/if}

        <div
            class="text-faint pointer-events-none absolute bottom-2 left-2 flex flex-col gap-0.5 text-[10px]">
            {#if hover?.anchor}
                <span class="text-accent">snaps to {anchorLabel(hover.anchor)}</span>
            {/if}
            {#if flagged.length}
                <span>
                    <span class="text-danger">●</span>
                    open end ·
                    <span class="text-warning">●</span>
                    on its net without an anchor
                </span>
            {/if}
            {#if clashes.length}
                <span>
                    <span class="text-danger">✕</span>
                    short ·
                    <span class="text-warning">✕</span>
                    under the board’s clearance or past its outline
                </span>
            {/if}
            {#each (view?.drawn?.issues ?? []).slice(0, 3) as issue, k (k)}
                <span class="text-danger">{issue.message}</span>
            {/each}
            <span>
                {unit} · drag pans, wheel zooms; Enter ends a line, Esc cancels · keys: T trace, P polygon,
                Z zone, V via, F fence, C part, Esc select, Delete removes, Ctrl+Z undoes
            </span>
        </div>
        {#if error}
            <button
                type="button"
                class="bg-panel text-danger border-line absolute top-2 left-1/2 max-w-md -translate-x-1/2 rounded-md border px-2 py-1 text-xs shadow"
                title="Dismiss"
                onclick={() => (error = null)}>
                {error}
            </button>
        {/if}

        <div class="absolute top-1.5 right-1.5 flex flex-col gap-1">
            <button
                type="button"
                class="btn btn-ghost btn-sm bg-panel/80 size-7 px-0"
                title="Fit the board in the view"
                aria-label="Fit the view"
                onclick={fit}>
                <Icon icon={scan} class="size-3.5" />
            </button>
            <button
                type="button"
                class="btn btn-ghost btn-sm bg-panel/80 size-7 px-0"
                title="Back to the 3D view"
                aria-label="3D view"
                onclick={() => setViewSwitch(store.id, 'layout', false)}>
                <Icon icon={box} class="size-3.5" />
            </button>
        </div>
    </div>
</div>

<svelte:window onkeydowncapture={keydown} />
