<script lang="ts" module>
    /** Each project's view, kept while sections change. */
    const views = new Map<string, { cx: number; cz: number; scale: number }>();
</script>

<script lang="ts">
    import { withPlacedLoads } from '$lib/anchors';
    import { shownDevices } from '$lib/hiddenDevices';
    import { drawn } from '$lib/stretches';
    import { page } from '$app/state';
    import { untrack } from 'svelte';
    import { loadSurfaces } from '$lib/surfaces.svelte';
    import { serverSurface } from '$lib/surfaces';
    import type { LoftInfo } from '$lib/swept';
    import Icon from '@iconify/svelte';
    import plus from '@iconify-icons/lucide/plus';
    import trash from '@iconify-icons/lucide/trash-2';
    import scan from '@iconify-icons/lucide/scan';
    import gridIcon from '@iconify-icons/lucide/grid-3x3';
    import gridSnapIcon from '@iconify-icons/lucide/grid-2x2-check';
    import magnet from '@iconify-icons/lucide/magnet';
    import gridLinesIcon from '@iconify-icons/lucide/grid-lines';
    import type {
        Boundary,
        Face,
        PointExprInfo,
        TransformExprInfo
    } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import { appendObject, deleteGroup, deleteObject } from '$lib/objects';
    import { cssColor } from '$lib/materials';
    import {
        holdersOf,
        objectOf,
        operationLabels,
        kindLabels,
        type BooleanInfo,
        type WrapInfo,
        type HolderInfo,
        type ObjectInfo
    } from '$lib/nodes';
    import { isSpan, portLines } from '$lib/excitations';
    import { constant, formatAt, niceStep } from '$lib/geometry';
    import {
        drawOrder,
        extent2d,
        outline,
        outlineBounds,
        outlineContains,
        outlineEdges,
        outlinePath,
        placed as placeOutline,
        worldOutline,
        type Bounds
    } from '$lib/shapes';
    import { conductorMaterial, shownConductors } from '$lib/conductors';
    import {
        directions,
        features,
        shifted,
        snapMove,
        snapSide,
        snapTurn,
        type Features,
        type Snap
    } from '$lib/snap';
    import {
        affineOf,
        apply,
        applyLinear,
        compose,
        determinant,
        IDENTITY,
        inverse,
        isPlaced,
        mapHolders,
        ownMap,
        plainTransform,
        svgMatrix,
        transformSource,
        transformValues,
        type Affine,
        type TransformValues,
        type XZ
    } from '$lib/transform';
    import { planeMap } from '$lib/copies';
    import { devicePlace, glyphLength, loadsOf, pathBeside, type Load } from '$lib/loadSymbols';
    import { glyph, glyphPaths } from '$lib/schematic';
    import { apply3 } from '$lib/solids';
    import * as THREE from 'three';
    import {
        bodyCopies,
        leafWorld as savedLeafWorld,
        drawnBodies,
        groupContentBounds,
        isInside,
        isWithin,
        middle,
        shapeBounds,
        type Body
    } from '$lib/tree';
    import { formatNumber, lengthUnits } from '$lib/units';
    import { select, selectGroup, selectedGroup, selectedId, viewedLoad } from '$lib/selection';
    import { ui, type CanvasGrid } from '$lib/state/ui.svelte';
    import { drawnNodes, meshView2d } from '$lib/meshView';
    import { currentLoop, voltagePath, type MeshLines, type Vec3 } from '$lib/integrals';
    import { loadMesh } from '$lib/state/meshLoader.svelte';
    import MeshPicker from './MeshPicker.svelte';

    let { store }: { store: ProjectStore } = $props();

    // Loads where the geometry puts them, less those the views leave out.
    const details = $derived(shownDevices(withPlacedLoads(drawn(store.details!)), true));
    const unit = $derived(lengthUnits[details.units.length]);
    const section = $derived(page.params.section);
    const inGeometry = $derived(section === 'geometry');
    const selectedObject = $derived(inGeometry ? (objectOf(details, selectedId()) ?? null) : null);
    const selectedGroupInfo = $derived(
        inGeometry
            ? (holdersOf(details).find((holder) => holder.id === selectedGroup()) ?? null)
            : null
    );
    /** Whether clicks pass through a node: it or a group around it was set so. */
    const passes = (id: number) =>
        ui.clickThrough(store.id).some((node) => isWithin(details, id, node));
    /** Whether a node is hidden in the views: it or a group around it. */
    const hidden = (id: number) => ui.hidden(store.id).some((node) => isWithin(details, id, node));
    /** Whether a node is the selected one or inside the selected group. */
    const chosen = (id: number) =>
        inGeometry &&
        (id === selectedId() ||
            (selectedGroupInfo != null && isWithin(details, id, selectedGroupInfo.id)));
    /** The load shown as selected: its section's, or the one picked in the geometry tree. */
    const shownLoad = $derived(viewedLoad(section));
    const selectedExcitation = $derived(shownLoad.section === 'excitations' ? shownLoad.id : null);
    const selectedOutput = $derived(
        shownLoad.section === 'outputs'
            ? (details.outputs.find((o) => o.id === shownLoad.id) ?? null)
            : null
    );
    const background = $derived(details.materials.find((m) => m.id === details.domain.background));
    const extent = $derived(extent2d(details));

    let width = $state(800);
    let height = $state(500);
    let error = $state<string | null>(null);
    let cursor = $state<XZ | null>(null);

    // The mesh a setup's mesher makes of the last built model, drawn over
    // the geometry while the model is up to date.
    const meshes = loadMesh(() => store, meshView2d);
    const mesh = $derived(meshes.mesh);
    /** Three significant digits: enough to compare meshes while tuning. */
    const short = (value: number) => formatNumber(Number(value.toPrecision(3)));
    const patchStyle = { fine: '', coarse: 'fill-warn/25', poor: 'fill-danger/30' };

    // ---- The view: a center in project units and pixels per unit, z up.

    $effect(() => {
        void [details.geometry, details.parameters];
        untrack(() => loadSurfaces(details));
    });

    let view = $state(untrack(() => views.get(store.id)) ?? null);
    /** Until the view is panned or zoomed, it follows the canvas size. */
    let placed = $state(untrack(() => views.has(store.id)));
    $effect(() => {
        if (view && placed) views.set(store.id, view);
    });

    function fit() {
        const outer = extent?.outer ?? { x: [0, 10], z: [0, 10] };
        const [w, h] = [outer.x[1] - outer.x[0] || 10, outer.z[1] - outer.z[0] || 10];
        const scale = Math.min((width - 60) / w, (height - 50) / h);
        view = {
            cx: (outer.x[0] + outer.x[1]) / 2,
            cz: (outer.z[0] + outer.z[1]) / 2,
            scale: scale > 0 ? scale : 1
        };
    }

    $effect(() => {
        // Follows the size only: fit sets the view, which must not run this again.
        if (width > 0 && height > 0 && untrack(() => !view || !placed)) untrack(fit);
    });

    const v = $derived(view ?? { cx: 0, cz: 0, scale: 1 });
    const px = (x: number) => width / 2 + (x - v.cx) * v.scale;
    const pz = (z: number) => height / 2 - (z - v.cz) * v.scale;

    type OutputMark =
        | { type: 'point'; x: number; y: number }
        | { type: 'region'; x: number; y: number; width: number; height: number }
        | { type: 'path'; points: [number, number][] }
        | { type: 'loop'; points: [number, number][] };

    /**
     * The selected output on screen: a probe's point, a monitor's region, a voltage's path
     * from its first end to its second, a current's loop with the way it runs; on the mesh
     * where it is shown, as the solver takes them.
     */
    /** Where an output's name goes: by its point, region corner or first end. */
    const markLabel = (mark: OutputMark): [number, number] =>
        mark.type === 'point' || mark.type === 'region' ? [mark.x, mark.y] : mark.points[0];

    const outputMark = $derived.by((): OutputMark | null => {
        if (!selectedOutput || !extent) return null;
        const kind = selectedOutput.kind;
        const { x, z } = extent.outer;
        const at = (p: PointExprInfo): Vec3 => [
            (p.x ? constant(p.x.value) : null) ?? (x[0] + x[1]) / 2,
            0,
            (p.z ? constant(p.z.value) : null) ?? (z[0] + z[1]) / 2
        ];
        const screen = (point: Vec3): [number, number] => [px(point[0]), pz(point[2])];
        const lines: MeshLines | null = mesh
            ? { lines: [mesh.x, null, mesh.z], extent: [mesh.extentX, null, mesh.extentZ] }
            : null;
        switch (kind.type) {
            case 'field_probe': {
                const [sx, sy] = screen(at(kind.position));
                return { type: 'point', x: sx, y: sy };
            }
            case 'field_monitor': {
                if (!kind.region) return null;
                const [x1, y1] = screen(at(kind.region.min));
                const [x2, y2] = screen(at(kind.region.max));
                return {
                    type: 'region',
                    x: Math.min(x1, x2),
                    y: Math.min(y1, y2),
                    width: Math.abs(x2 - x1),
                    height: Math.abs(y2 - y1)
                };
            }
            case 'voltage':
                return {
                    type: 'path',
                    points: voltagePath(at(kind.position), at(kind.end), lines).map(screen)
                };
            case 'current':
                return {
                    type: 'loop',
                    points: currentLoop(
                        at(kind.region.min),
                        at(kind.region.max),
                        1,
                        lines
                    ).corners.map(screen)
                };
            default:
                return null;
        }
    });

    /** The selected waveguide port's voltage paths, on its face, as the solver takes them. */
    const portMarks = $derived.by((): { mark: OutputMark; label: string }[] => {
        if (shownLoad.section !== 'excitations' || !extent) return [];
        const port = details.excitations.find((entry) => entry.id === shownLoad.id);
        if (!port) return [];
        const lines: MeshLines | null = mesh
            ? { lines: [mesh.x, null, mesh.z], extent: [mesh.extentX, null, mesh.extentZ] }
            : null;
        const toScreen = (point: Vec3): [number, number] => [px(point[0]), pz(point[2])];
        return portLines(port.kind, [extent.outer.x, [0, 0], extent.outer.z]).flatMap((line) =>
            line.path
                ? [
                      {
                          mark: {
                              type: 'path' as const,
                              points: voltagePath(line.path[0], line.path[1], lines).map(toScreen)
                          },
                          label: `mode ${line.mode + 1} V`
                      }
                  ]
                : []
        );
    });
    const screen = ([x, z]: XZ): XZ => [px(x), pz(z)];
    const gridSettings = $derived(ui.canvasGrid(store.id));
    let gridOpen = $state(false);
    const setGrid = (change: Partial<CanvasGrid>) =>
        ui.setCanvasGrid(store.id, { ...gridSettings, ...change });

    /** Ctrl snaps, to what the snap buttons turn on. */
    const snapping = (event: PointerEvent) => event.ctrlKey || event.metaKey;
    /** How near, in pixels, a point or edge must be to snap to it. */
    const SNAP_PIXELS = 8;
    const digitsOf = (step: number) => Math.max(0, Math.ceil(-Math.log10(step) - 1e-9));
    const toWorld = (sx: number, sy: number): XZ => [
        v.cx + (sx - width / 2) / v.scale,
        v.cz - (sy - height / 2) / v.scale
    ];
    const viewTransform = $derived(
        `translate(${width / 2 - v.cx * v.scale} ${height / 2 + v.cz * v.scale}) scale(${v.scale})`
    );

    // ---- Transforms, with the one being dragged as it is drawn.

    type Kind = 'object' | 'group';
    /** `exact`: snapped to an object, so committed unrounded to stay on it. */
    type Draft = { kind: Kind; id: number; values: TransformValues; exact?: boolean };
    let draft = $state<Draft | null>(null);

    function valuesOf(kind: Kind, id: number, transform: TransformExprInfo | undefined) {
        if (draft && draft.kind === kind && draft.id === id) return draft.values;
        return transformValues(transform);
    }

    /** A node's own map: its placement, or its transform as being dragged. */
    function ownOf(kind: Kind, node: ObjectInfo | HolderInfo): Affine | null {
        if (isPlaced(node)) return ownMap(node);
        const values = valuesOf(kind, node.id, node.transform);
        return values && affineOf(values);
    }

    function groupWorld(group: number | null | undefined): Affine | null {
        let world = IDENTITY;
        for (const entry of mapHolders(details, group)) {
            const map = ownOf('group', entry);
            if (!map) return null;
            world = compose(map, world);
        }
        return world;
    }

    function objectWorld(object: ObjectInfo): Affine | null {
        const outer = object.top_level ? IDENTITY : groupWorld(object.parent);
        const own = ownOf('object', object);
        return outer && own && compose(outer, own);
    }

    /** Where a body's object is drawn: where it is, then where its copy is. */
    function leafWorld(leaf: Extract<Body, { kind: 'object' }>): Affine | null {
        // A graded copy is drawn as saved: its fields are its own.
        if (leaf.details) return savedLeafWorld(leaf.details, leaf);
        const world = objectWorld(leaf.object);
        return world && (leaf.copy ? compose(planeMap(leaf.copy), world) : world);
    }

    /**
     * A boolean drawn as masks: each node of its body one, white where it
     * is; a union paints its parts, a subtraction paints its body and
     * blacks out the rest, an intersection nests its parts' masks.
     */
    type Mask =
        | { kind: 'path'; id: string; path: string; matrix: string }
        | { kind: 'union' | 'subtract' | 'intersect'; id: string; parts: Mask[] };

    /** A body's masks, its leaves' places where they are now; `null` while one has none. */
    function maskOf(body: Body, prefix: string, counter: { n: number }): Mask | null {
        const id = `${prefix}-${counter.n++}`;
        if (body.kind === 'object') {
            const form = outline(body.object.shape);
            const world = leafWorld(body);
            if (!form || !world) return null;
            return { kind: 'path', id, path: outlinePath(form), matrix: svgMatrix(world) };
        }
        const parts = body.operands.map((operand) => maskOf(operand, prefix, counter));
        if (parts.some((part) => !part)) return null;
        return { kind: body.operation, id, parts: parts as Mask[] };
    }

    /** Whether a body holds a world point, as the model has it. */
    function bodyHolds(body: Body, at: XZ): boolean {
        if (body.kind === 'object') {
            const form = outline(body.object.shape);
            const world = leafWorld(body);
            return !!form && !!world && outlineContains(placeOutline(form, world), at);
        }
        const inside = body.operands.map((operand) => bodyHolds(operand, at));
        if (body.operation === 'union') return inside.some(Boolean);
        if (body.operation === 'intersect') return inside.every(Boolean);
        return inside[0] && !inside.slice(1).some(Boolean);
    }

    type DrawnObject = {
        kind: 'object';
        /** Unique among what is drawn: copies of an object share its id. */
        key: string;
        id: number;
        name: string;
        object: ObjectInfo;
        path: string | null;
        /** A trace's boundary, stroked in place of `path`'s outline. */
        edges: string | null;
        matrix: string;
        fill: (typeof details.materials)[number] | undefined;
    };
    type DrawnBoolean = {
        kind: 'boolean';
        key: string;
        id: number;
        name: string;
        node: BooleanInfo | WrapInfo | LoftInfo;
        body: Body;
        mask: Mask | null;
        /** The boundary the server makes, as a path, in place of the masks. */
        loops: string | null;
        /** Where its masks paint, in the drawing's units, z negated. */
        region: { x: number; y: number; width: number; height: number } | null;
        /** Its operands' outlines. */
        outlines: { path: string; matrix: string }[];
        fill: (typeof details.materials)[number] | undefined;
    };

    /** The copies a mask leaves out, as outlines. */
    const ghosts = $derived(
        drawnBodies(details, true).flatMap(({ node, body }, n) =>
            bodyCopies(body).flatMap((leaf, k) => {
                const form = outline(leaf.object.shape);
                const world = leafWorld(leaf);
                return form && world
                    ? [
                          {
                              key: `ghost-${n}-${node.id}-${k}`,
                              path: outlinePath(form),
                              matrix: svgMatrix(world)
                          }
                      ]
                    : [];
            })
        )
    );

    const objects = $derived(
        drawnBodies(details).flatMap(({ node, body }): (DrawnObject | DrawnBoolean)[] => {
            const fill = details.materials.find((m) => m.id === node.material);
            if (node.kind === 'object') {
                // An object, or its copies each on its own.
                return bodyCopies(body).map((leaf, k) => {
                    const form = outline((leaf.details ? leaf.object : node).shape);
                    const world = leafWorld(leaf);
                    return {
                        kind: 'object',
                        key: `object-${node.id}-${k}`,
                        id: node.id,
                        name: node.name,
                        object: node,
                        path: form && world ? outlinePath(form) : null,
                        edges: form && world ? outlineEdges(form) : null,
                        matrix: world ? svgMatrix(world) : '',
                        fill
                    };
                });
            }
            const mask = maskOf(body, `boolean-${node.id}`, { n: 0 });
            const server = serverSurface(details, node);
            const loops = server?.loops?.length
                ? server.loops
                      .map((points) => {
                          const pairs: string[] = [];
                          for (let k = 0; k + 1 < points.length; k += 2)
                              pairs.push(`${points[k]},${-points[k + 1]}`);
                          return `M${pairs.join('L')}Z`;
                      })
                      .join('')
                : null;
            const leaves = bodyCopies(body).flatMap((leaf) => {
                const form = outline(leaf.object.shape);
                const world = leafWorld(leaf);
                return form && world ? [{ form, world }] : [];
            });
            const boxes = leaves.map(({ form, world }) => outlineBounds(placeOutline(form, world)));
            const pad = 1e-3 * Math.max(1, ...boxes.map((b) => b.x[1] - b.x[0] + b.z[1] - b.z[0]));
            const region = boxes.length
                ? {
                      x: Math.min(...boxes.map((b) => b.x[0])) - pad,
                      y: -Math.max(...boxes.map((b) => b.z[1])) - pad,
                      width:
                          Math.max(...boxes.map((b) => b.x[1])) -
                          Math.min(...boxes.map((b) => b.x[0])) +
                          2 * pad,
                      height:
                          Math.max(...boxes.map((b) => b.z[1])) -
                          Math.min(...boxes.map((b) => b.z[0])) +
                          2 * pad
                  }
                : null;
            return [
                {
                    kind: 'boolean',
                    key: `boolean-${node.id}`,
                    id: node.id,
                    name: node.name,
                    node,
                    body,
                    mask,
                    loops,
                    region,
                    outlines: leaves.map(({ form, world }) => ({
                        path: outlineEdges(form) ?? outlinePath(form),
                        matrix: svgMatrix(world)
                    })),
                    fill
                }
            ];
        })
    );

    /** A press on a boolean: where it fills, it is selected or moved, as an object is. */
    async function pressBoolean(event: PointerEvent, drawn: DrawnBoolean) {
        if (event.button !== 0 || !bodyHolds(drawn.body, toWorld(...pointer(event)))) return;
        if (selectedGroupInfo && node && isInside(details, drawn.node.id, selectedGroupInfo.id)) {
            startEdit(event, 'move', node);
            return;
        }
        event.stopPropagation();
        if (!inGeometry) {
            await selectGroup(store.id, drawn.id);
            return;
        }
        if (selectedGroupInfo?.id !== drawn.id) await selectGroup(store.id, drawn.id);
        if (node && node.id === drawn.id) startEdit(event, 'move', node);
    }

    // ---- The gizmo of the selected object or group.

    type Node = {
        kind: Kind;
        id: number;
        name: string;
        transform: TransformExprInfo | undefined;
        /** What it holds, in the frame its transform moves. */
        bounds: Bounds;
        /** Its frame and its parent's, to where things are. */
        world: Affine;
        parent: Affine;
    };

    const node = $derived.by((): Node | null => {
        const target = selectedObject ?? selectedGroupInfo;
        if (!target) return null;
        const kind: Kind = selectedObject ? 'object' : 'group';
        const bounds =
            kind === 'object'
                ? shapeBounds(target as ObjectInfo)
                : groupContentBounds(details, target.id);
        const parent = groupWorld(target.parent);
        const world = kind === 'object' ? objectWorld(target as ObjectInfo) : groupWorld(target.id);
        if (!bounds || !parent || !world) return null;
        return {
            kind,
            id: target.id,
            name: target.name,
            transform: target.transform,
            bounds,
            world,
            parent
        };
    });

    type Handle = { key: string; at: XZ; sx: number; sz: number };

    const gizmo = $derived.by(() => {
        if (!node) return null;
        const { bounds: b, world } = node;
        const corner = (x: number, z: number) => screen(apply(world, [x, z]));
        const [x0, x1] = b.x;
        const [z0, z1] = b.z;
        const [xm, zm] = middle(b);
        const handles: Handle[] = [
            { key: 'sw', at: [x0, z0], sx: -1, sz: -1 },
            { key: 's', at: [xm, z0], sx: 0, sz: -1 },
            { key: 'se', at: [x1, z0], sx: 1, sz: -1 },
            { key: 'e', at: [x1, zm], sx: 1, sz: 0 },
            { key: 'ne', at: [x1, z1], sx: 1, sz: 1 },
            { key: 'n', at: [xm, z1], sx: 0, sz: 1 },
            { key: 'nw', at: [x0, z1], sx: -1, sz: 1 },
            { key: 'w', at: [x0, zm], sx: -1, sz: 0 }
        ];
        const center = corner(xm, zm);
        const top = corner(xm, z1);
        let [dx, dy] = [top[0] - center[0], top[1] - center[1]];
        const length = Math.hypot(dx, dy);
        [dx, dy] = length > 1e-6 ? [dx / length, dy / length] : [0, -1];
        const values = valuesOf(node.kind, node.id, node.transform);
        const pivot = values
            ? screen(
                  apply(node.parent, [
                      values.translate[0] + values.origin[0],
                      values.translate[1] + values.origin[1]
                  ])
              )
            : center;
        return {
            frame: [corner(x0, z0), corner(x1, z0), corner(x1, z1), corner(x0, z1)]
                .map(([x, y]) => `${x},${y}`)
                .join(' '),
            handles: handles.map((handle) => {
                const at = corner(...handle.at);
                return {
                    ...handle,
                    screen: at,
                    cursor: resizeCursor([at[0] - center[0], at[1] - center[1]])
                };
            }),
            top,
            knob: [top[0] + dx * 26, top[1] + dy * 26] as XZ,
            pivot
        };
    });

    // ---- Dragging: the view, or the selected node's transform.

    type Drag =
        | { mode: 'pan'; start: XZ; from: { cx: number; cz: number } }
        | {
              mode: 'move' | 'rotate' | 'scale';
              node: Node;
              start: XZ;
              screenStart: XZ;
              values: TransformValues;
              handle?: Handle;
              moved: boolean;
              /**
               * What moves and what it may snap to, in place when the drag
               * began: features, the directions of their edges and axes, and
               * for scaling the still features in the frame scale acts in.
               */
              snapping?: {
                  moving: Features[];
                  still: Features[];
                  turning: number[];
                  lines: number[];
                  frame?: Features[];
              };
          };
    /** Where the drag snapped to an object, to mark it. */
    let snapMark = $state<Snap | null>(null);

    /** The features and directions of what a node moves, and of every other drawn object. */
    function snapFeatures(target: Node) {
        const moving: Features[] = [];
        const still: Features[] = [];
        const turning: number[] = [];
        const lines: number[] = [];
        for (const object of drawOrder(details)) {
            const shape = worldOutline(details, object);
            if (!shape) continue;
            const moves =
                target.kind === 'object'
                    ? object.id === target.id
                    : isInside(details, object.parent, target.id);
            (moves ? moving : still).push(features(shape));
            (moves ? turning : lines).push(...directions(shape));
        }
        return { moving, still, turning, lines };
    }
    let drag = $state<Drag | null>(null);
    let svg = $state<SVGSVGElement>();

    function pointer(event: PointerEvent): XZ {
        const rect = svg!.getBoundingClientRect();
        return [event.clientX - rect.left, event.clientY - rect.top];
    }

    function startPan(event: PointerEvent) {
        if (!view) return;
        placed = true;
        drag = { mode: 'pan', start: pointer(event), from: { cx: view.cx, cz: view.cz } };
        svg!.setPointerCapture(event.pointerId);
    }

    /**
     * Starts editing a node's transform. Plain numbers only: an expression
     * is edited in the form. Rotation and scale put an unset pivot in the
     * middle first, without moving anything.
     */
    function startEdit(
        event: PointerEvent,
        mode: 'move' | 'rotate' | 'scale',
        target: Node,
        handle?: Handle
    ) {
        error = null;
        if (!plainTransform(target.transform)) {
            error = `‘${target.name}’ has a transform with expressions: edit it in the form`;
            return;
        }
        // Nudges not saved yet are saved now, and the drag goes on from them.
        const nudged = nudge?.kind === target.kind && nudge.id === target.id ? nudge.values : null;
        if (nudge) saveNudge();
        let values = nudged ?? transformValues(target.transform);
        if (!values) return;
        if (mode !== 'move' && !target.transform?.origin) {
            const center = middle(target.bounds);
            const linear = affineOf({ ...values, translate: [0, 0], origin: [0, 0] });
            const shift: XZ = [-center[0], -center[1]];
            const turned = applyLinear(linear, shift);
            values = {
                ...values,
                origin: center,
                translate: [
                    values.translate[0] + shift[0] - turned[0],
                    values.translate[1] + shift[1] - turned[1]
                ]
            };
        }
        const at = pointer(event);
        drag = {
            mode,
            node: target,
            start: toWorld(...at),
            screenStart: at,
            values,
            handle,
            moved: false
        };
        svg!.setPointerCapture(event.pointerId);
        event.stopPropagation();
    }

    const degrees = (radians: number) => (radians * 180) / Math.PI;

    function moveDrag(event: PointerEvent) {
        const at = pointer(event);
        cursor = toWorld(...at);
        if (!drag) return;
        if (drag.mode === 'pan') {
            view = {
                ...v,
                cx: drag.from.cx - (at[0] - drag.start[0]) / v.scale,
                cz: drag.from.cz + (at[1] - drag.start[1]) / v.scale
            };
            return;
        }
        if (!drag.moved && Math.hypot(at[0] - drag.screenStart[0], at[1] - drag.screenStart[1]) < 3)
            return;
        drag.moved = true;
        const m = toWorld(...at);
        const start = drag.values;
        const back = inverse(drag.node.parent);
        if (!back) return;
        let values: TransformValues = start;
        let exact = false;
        snapMark = null;
        if (drag.mode === 'move') {
            let delta: XZ = [m[0] - drag.start[0], m[1] - drag.start[1]];
            // Objects first: a near point or edge wins over the grid.
            if (snapping(event) && gridSettings.snapObjects) {
                drag.snapping ??= snapFeatures(drag.node);
                const { moving, still } = drag.snapping;
                const hit = snapMove(
                    moving.map((f) => shifted(f, delta)),
                    still,
                    SNAP_PIXELS / v.scale
                );
                if (hit) {
                    delta = [delta[0] + hit.shift[0], delta[1] + hit.shift[1]];
                    if (hit.along) {
                        // Exact across the edge, rounded along it as plain drags are.
                        const step = 10 ** -digitsOf(niceStep(1 / v.scale, 1));
                        const round: XZ = [
                            Math.round(delta[0] / step) * step,
                            Math.round(delta[1] / step) * step
                        ];
                        const [ux, uz] = hit.along;
                        const k = (round[0] - delta[0]) * ux + (round[1] - delta[1]) * uz;
                        delta = [delta[0] + k * ux, delta[1] + k * uz];
                    }
                    snapMark = hit;
                    exact = true;
                }
            }
            const shift = applyLinear(back, delta);
            let translate: XZ = [start.translate[0] + shift[0], start.translate[1] + shift[1]];
            if (!exact && snapping(event) && gridSettings.snapGrid)
                translate = translate.map((t) => Math.round(t / snapStep) * snapStep) as XZ;
            values = { ...start, translate };
        } else if (drag.mode === 'rotate') {
            const q = apply(drag.node.parent, [
                start.translate[0] + start.origin[0],
                start.translate[1] + start.origin[1]
            ]);
            const angle = (p: XZ) => Math.atan2(p[1] - q[1], p[0] - q[0]);
            const sign = determinant(drag.node.parent) < 0 ? -1 : 1;
            let rotate = start.rotate + sign * degrees(angle(m) - angle(drag.start));
            if (event.shiftKey) rotate = Math.round(rotate / 15) * 15;
            else if (snapping(event) && (gridSettings.snapObjects || gridSettings.snapGrid)) {
                // Edges and axes turn parallel or perpendicular to others' or to the grid's.
                drag.snapping ??= snapFeatures(drag.node);
                const { turning, lines } = drag.snapping;
                const still = [
                    ...(gridSettings.snapObjects ? lines : []),
                    ...(gridSettings.snapGrid ? [0] : [])
                ];
                const turned = (sign * (rotate - start.rotate) * Math.PI) / 180;
                // SNAP_PIXELS where the pointer is.
                const reach = Math.max(Math.hypot(m[0] - q[0], m[1] - q[1]) * v.scale, 20);
                const delta = snapTurn(
                    turning.map((a) => a + turned),
                    still,
                    SNAP_PIXELS / reach
                );
                if (delta != null) {
                    rotate += sign * degrees(delta);
                    exact = true;
                }
            }
            rotate = ((((rotate + 180) % 360) + 360) % 360) - 180;
            values = { ...start, rotate };
        } else if (drag.handle) {
            const { handle, node: target } = drag;
            // The frame scale acts in (u): unturned, about the pivot.
            const [s, c] = [
                Math.sin((start.rotate * Math.PI) / 180),
                Math.cos((start.rotate * Math.PI) / 180)
            ];
            const pivot: XZ = [
                start.translate[0] + start.origin[0],
                start.translate[1] + start.origin[1]
            ];
            const toU = (p: XZ): XZ => {
                const local = apply(back, p);
                const [dx, dz] = [local[0] - pivot[0], local[1] - pivot[1]];
                return [c * dx + s * dz, -s * dx + c * dz];
            };
            const fromU = ([a, b]: XZ): XZ =>
                apply(target.parent, [pivot[0] + c * a - s * b, pivot[1] + s * a + c * b]);
            const h: XZ = [handle.at[0] - start.origin[0], handle.at[1] - start.origin[1]];
            /** The scale that takes the handle to `u`, or as near as its axes allow. */
            const scaleFor = (u: XZ): XZ => {
                const scale: XZ = [...start.scale];
                if (event.shiftKey) {
                    const scaled: XZ = [h[0] * start.scale[0], h[1] * start.scale[1]];
                    const norm = scaled[0] ** 2 + scaled[1] ** 2;
                    if (norm <= 1e-12) return scale;
                    const k = (u[0] * scaled[0] + u[1] * scaled[1]) / norm;
                    return [start.scale[0] * k, start.scale[1] * k];
                }
                if (handle.sx && Math.abs(h[0]) > 1e-12) scale[0] = u[0] / h[0];
                if (handle.sz && Math.abs(h[1]) > 1e-12) scale[1] = u[1] / h[1];
                return scale;
            };
            let scale = scaleFor(toU(m));
            if (snapping(event)) {
                const at: XZ = [h[0] * scale[0], h[1] * scale[1]];
                let goal: XZ | null = null;
                // Objects first: a corner lands on a point or an edge; a side lines up with a point.
                if (gridSettings.snapObjects) {
                    drag.snapping ??= snapFeatures(target);
                    const frame = (drag.snapping.frame ??= drag.snapping.still.map((f) => ({
                        points: f.points.map(toU),
                        edges: f.edges.map(([a, b]) => [toU(a), toU(b)] as [XZ, XZ])
                    })));
                    const unit = applyLinear(back, [1, 0]);
                    const tolerance = (SNAP_PIXELS / v.scale) * Math.hypot(unit[0], unit[1]);
                    if (handle.sx && handle.sz) {
                        const hit = snapMove([{ points: [at], edges: [] }], frame, tolerance);
                        if (hit) {
                            goal = [at[0] + hit.shift[0], at[1] + hit.shift[1]];
                            snapMark = { ...hit, at: fromU(goal) };
                        }
                    } else {
                        const axis = handle.sx ? 0 : 1;
                        const across = axis === 0 ? 1 : 0;
                        const sides = across === 0 ? target.bounds.x : target.bounds.z;
                        const span = sides.map(
                            (side) => (side - start.origin[across]) * scale[across]
                        ) as [number, number];
                        const point = snapSide(at[axis], axis, span, frame, tolerance);
                        if (point) {
                            goal = axis === 0 ? [point[0], at[1]] : [at[0], point[1]];
                            snapMark = { shift: [0, 0], at: fromU(point), kind: 'point' };
                        }
                    }
                }
                if (!goal && gridSettings.snapGrid)
                    goal = toU(fromU(at).map((t) => Math.round(t / snapStep) * snapStep) as XZ);
                if (goal) {
                    scale = scaleFor(goal);
                    exact = true;
                }
            }
            scale = scale.map((f) => (Math.abs(f) < 1e-3 ? (f < 0 ? -1e-3 : 1e-3) : f)) as XZ;
            values = { ...start, scale };
        }
        draft = { kind: drag.node.kind, id: drag.node.id, values, exact };
    }

    /** Rounds values to what the view can show, so a drag does not leave long decimals. */
    function rounded(values: TransformValues, exact = false): TransformValues {
        // As fine as the view shows, and as the grid needs, so snapped values stay on it.
        const decimals = (step: number) => {
            const text = String(Number(step.toPrecision(9)));
            return text.includes('.') ? text.split('.')[1].length : 0;
        };
        const digits = Math.max(digitsOf(niceStep(1 / v.scale, 1)), decimals(snapStep));
        const length = (value: number) => {
            const fixed = Number(value.toFixed(Math.min(12, digits)));
            return fixed === 0 ? 0 : fixed;
        };
        return {
            translate: exact ? values.translate : (values.translate.map(length) as XZ),
            origin: values.origin.map(length) as XZ,
            // Snapped turns and scales stay as exact as they snapped.
            rotate: Number(exact ? values.rotate.toPrecision(10) : values.rotate.toFixed(2)),
            scale: values.scale.map((f) => Number(exact ? f.toPrecision(10) : f.toFixed(4))) as XZ
        };
    }

    async function endDrag(event: PointerEvent) {
        const finished = drag;
        const changed = draft;
        drag = null;
        snapMark = null;
        if (finished?.mode === 'pan') {
            // A click on empty space clears the selection.
            const at = pointer(event);
            const still = Math.hypot(at[0] - finished.start[0], at[1] - finished.start[1]) < 3;
            if (still && inGeometry && (selectedObject || selectedGroupInfo))
                await select(store.id, 'geometry', null);
            return;
        }
        if (!finished || !finished.moved || !changed) {
            draft = null;
            return;
        }
        const transform = transformSource(rounded(changed.values, changed.exact), true);
        try {
            await edits.nodes.update(store, changed.id, { transform });
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            draft = null;
        }
    }

    // ---- Nudging: arrow keys move the selection a grid step, saved once a burst ends.

    const NUDGE_PAUSE = 400;
    const ARROWS: Record<string, XZ> = {
        ArrowLeft: [-1, 0],
        ArrowRight: [1, 0],
        ArrowUp: [0, 1],
        ArrowDown: [0, -1]
    };

    /** Nudges not saved yet: where they put the node, and the timer that saves them. */
    let nudge: { kind: Kind; id: number; values: TransformValues; timer: number } | null = null;

    function nudgeBy(event: KeyboardEvent, [dx, dz]: XZ) {
        const target = node;
        if (!target || drag) return;
        event.preventDefault();
        if (!plainTransform(target.transform)) {
            error = `‘${target.name}’ has a transform with expressions: edit it in the form`;
            return;
        }
        const ongoing = nudge?.kind === target.kind && nudge.id === target.id ? nudge : null;
        if (nudge && !ongoing) saveNudge();
        const base = ongoing?.values ?? transformValues(target.transform);
        const back = inverse(target.parent);
        if (!base || !back) return;
        const step = event.shiftKey ? gridSteps.major : snapStep;
        const shift = applyLinear(back, [dx * step, dz * step]);
        const values = {
            ...base,
            translate: [base.translate[0] + shift[0], base.translate[1] + shift[1]] as XZ
        };
        if (ongoing) clearTimeout(ongoing.timer);
        nudge = {
            kind: target.kind,
            id: target.id,
            values,
            timer: window.setTimeout(saveNudge, NUDGE_PAUSE)
        };
        draft = { kind: target.kind, id: target.id, values, exact: false };
    }

    async function saveNudge() {
        const done = nudge;
        if (!done) return;
        clearTimeout(done.timer);
        const transform = transformSource(rounded(done.values), true);
        try {
            await edits.nodes.update(store, done.id, { transform });
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            // Unless more nudges came meanwhile: they go on from these values.
            if (nudge === done) {
                nudge = null;
                draft = null;
            }
        }
    }

    function cancelDrag(event: KeyboardEvent) {
        if (event.key === 'Escape' && gridOpen) {
            event.preventDefault();
            gridOpen = false;
        }
        if (event.key === 'Escape' && nudge) {
            event.preventDefault();
            clearTimeout(nudge.timer);
            nudge = null;
            draft = null;
        }
        if (event.key === 'Escape' && drag) {
            event.preventDefault();
            drag = null;
            snapMark = null;
            draft = null;
        }
    }

    function zoom(event: WheelEvent) {
        event.preventDefault();
        const at = pointer(event as unknown as PointerEvent);
        const before = toWorld(...at);
        const scale = v.scale * Math.exp(-event.deltaY * 0.0015);
        placed = true;
        view = {
            scale,
            cx: before[0] - (at[0] - width / 2) / scale,
            cz: before[1] + (at[1] - height / 2) / scale
        };
    }

    $effect(() => {
        const target = svg;
        if (!target) return;
        target.addEventListener('wheel', zoom, { passive: false });
        return () => target.removeEventListener('wheel', zoom);
    });

    /** A press on an object: the selected group it is in moves, else the object. */
    async function pressObject(event: PointerEvent, object: ObjectInfo) {
        if (event.button !== 0) return;
        if (selectedGroupInfo && node && isInside(details, object.parent, selectedGroupInfo.id)) {
            startEdit(event, 'move', node);
            return;
        }
        event.stopPropagation();
        if (selectedObject?.id !== object.id) await select(store.id, 'geometry', object.id);
        if (node && node.kind === 'object' && node.id === object.id) startEdit(event, 'move', node);
    }

    // ---- Faces, ports and plane waves.

    const faceStyles: Record<Boundary, { label: string; style: string }> = {
        open: { label: 'open', style: 'stroke-muted [stroke-dasharray:3_3]' },
        electric: { label: 'PEC', style: 'stroke-fg [stroke-width:3]' },
        magnetic: { label: 'PMC', style: 'stroke-accent [stroke-width:3]' },
        periodic: { label: 'periodic', style: 'stroke-ok [stroke-dasharray:6_2]' }
    };
    /** The faces of the x–z plane: the y faces lie in it, not across. */
    type PlaneFace = Exclude<Face, 'y_min' | 'y_max'>;
    const faceKeys: PlaneFace[] = ['x_min', 'x_max', 'z_min', 'z_max'];

    function faceLine(face: PlaneFace, outer: Bounds) {
        const [x0, x1] = outer.x.map(px);
        const [z0, z1] = outer.z.map(pz);
        return {
            x_min: { x1: x0, y1: z0, x2: x0, y2: z1 },
            x_max: { x1: x1, y1: z0, x2: x1, y2: z1 },
            z_min: { x1: x0, y1: z0, x2: x1, y2: z0 },
            z_max: { x1: x0, y1: z1, x2: x1, y2: z1 }
        }[face];
    }

    /** Pixels the bracket of a port reaches into the domain at its ends. */
    const BRACKET = 6;

    /** A port is a bracket along its stretch of its face, ticks pointing inward. */
    type Source =
        | {
              id: number;
              name: string;
              port: true;
              x1: number;
              y1: number;
              x2: number;
              y2: number;
              /** The inward normal on screen. */
              nx: number;
              ny: number;
          }
        | { id: number; name: string; port: false; x1: number; y1: number; x2: number; y2: number };

    const sources = $derived.by((): Source[] => {
        if (!extent) return [];
        const { x, z } = extent.outer;
        const center = [(x[0] + x[1]) / 2, (z[0] + z[1]) / 2];
        return details.excitations.flatMap((excitation, index): Source[] => {
            const kind = excitation.kind;
            if (kind.type === 'waveguide_port') {
                if (kind.face === 'y_min' || kind.face === 'y_max') return [];
                const line = faceLine(kind.face, extent.outer);
                const alongX = kind.face === 'z_min' || kind.face === 'z_max';
                const span = kind.region && isSpan(kind.region) ? kind.region : null;
                const start = span ? constant(span.start.value) : null;
                const end = span ? constant(span.end.value) : null;
                if (start != null && end != null) {
                    if (alongX) [line.x1, line.x2] = [px(start), px(end)];
                    else [line.y1, line.y2] = [pz(start), pz(end)];
                }
                // Screen y grows downward, z upward.
                const [nx, ny] = {
                    x_min: [1, 0],
                    x_max: [-1, 0],
                    z_min: [0, -1],
                    z_max: [0, 1]
                }[kind.face];
                return [{ id: excitation.id, name: excitation.name, port: true, ...line, nx, ny }];
            }
            if (kind.type !== 'plane_wave') return [];
            const theta = constant(kind.direction.theta.value);
            const phi = constant(kind.direction.phi.value);
            if (theta == null || phi == null) return [];
            const [t, p] = [(theta * Math.PI) / 180, (phi * Math.PI) / 180];
            const [kx, kz] = [Math.sin(t) * Math.cos(p), Math.cos(t)];
            const length = 40;
            const [cx, cz] = [px(center[0]), pz(center[1])];
            const shift = index * 10;
            return [
                {
                    id: excitation.id,
                    name: excitation.name,
                    port: false,
                    x1: cx - kx * length + shift,
                    y1: cz + kz * length,
                    x2: cx + kx * length * 0.2 + shift,
                    y2: cz - kz * length * 0.2
                }
            ];
        });
    });

    /** The fewest pixels a glyph is long: a small device grows to it. */
    const GLYPH = 36;

    /**
     * A lumped element or discrete source on screen, in one copy. In the plane
     * (with an end): its path, its glyph at the device's middle edge along the
     * path, and its terminals. Along y (no end): a ring at its point, ⊗ for a
     * device pointing along +y, into the screen, ⊙ for −y, empty for one with
     * no direction, and its glyph as a tag above.
     */
    type LoadMark = {
        load: Load;
        key: string;
        chosen: boolean;
        color: string | null;
        stroke: string;
        fill: string;
        terminals: [number, number][];
    } & (
        | {
              across: false;
              paths: [number, number][][];
              x: number;
              y: number;
              angle: number;
              length: number;
          }
        | { across: true; x: number; y: number; way: 1 | -1 | 0 }
    );

    const loadMarks = $derived.by((): LoadMark[] => {
        const marks: LoadMark[] = [];
        const at = (p: Load['position'], map: Load['copies'][number]): Vec3 | null => {
            const x = p.x ? constant(p.x.value) : null;
            const z = p.z ? constant(p.z.value) : null;
            return x == null || z == null ? null : apply3(map, [x, 0, z]);
        };
        for (const load of loadsOf(details)) {
            const chosen = shownLoad.section === load.section && shownLoad.id === load.id;
            const shape = glyph(load.kind);
            load.copies.forEach((map, copy) => {
                const start = at(load.position, map);
                if (!start) return;
                const key = `${load.section}-${load.id}-${copy}`;
                const screen = (point: THREE.Vector3): [number, number] => [
                    px(point.x),
                    pz(point.z)
                ];
                const end = load.end ? at(load.end, map) : null;
                if (!end) {
                    // The tag says what it is; the ring which way it points.
                    const tag =
                        'reverse' in load.kind ? glyph({ ...load.kind, reverse: false }) : shape;
                    const paths = glyphPaths(tag, GLYPH * 0.8);
                    const way =
                        'reverse' in load.kind && load.kind.reverse != null
                            ? load.kind.reverse
                                ? -1
                                : 1
                            : 0;
                    const [x, y] = [px(start[0]), pz(start[2])];
                    marks.push({
                        load,
                        key,
                        chosen,
                        color: shape.color,
                        ...paths,
                        terminals: [],
                        across: true,
                        x,
                        y,
                        way
                    });
                    return;
                }
                const place = devicePlace(new THREE.Vector3(...start), new THREE.Vector3(...end));
                if (!(place.total > 0)) return;
                const length = Math.max(GLYPH, glyphLength(place) * v.scale);
                const [x, y] = screen(place.middle);
                marks.push({
                    load,
                    key,
                    chosen,
                    color: shape.color,
                    ...glyphPaths(shape, length),
                    terminals: [screen(place.points[0]), screen(place.points.at(-1)!)],
                    across: false,
                    // The path beside the glyph, never through it.
                    paths: pathBeside(place.points, length / v.scale / 2).map((part) =>
                        part.map(screen)
                    ),
                    x,
                    y,
                    // Screen y grows downward, z upward.
                    angle: (Math.atan2(-place.direction.z, place.direction.x) * 180) / Math.PI,
                    length
                });
            });
        }
        return marks;
    });

    // ---- The grid: lines at round values across what is in view.

    /** One step for both axes, so the grid has square cells: round values about 90 px apart. */
    const labelStep = $derived(niceStep(1 / v.scale, 90));
    const grid = $derived.by(() => {
        const [x0, z1] = toWorld(0, 0);
        const [x1, z0] = toWorld(width, height);
        return { x: multiples(x0, x1, labelStep), z: multiples(z0, z1, labelStep) };
    });

    /** Multiples of the step in [a, b]; with `skip`, leaves out every skip-th. */
    function multiples(a: number, b: number, step: number, skip = 0): number[] {
        const result: number[] = [];
        for (let k = Math.ceil(a / step); k * step <= b && result.length < 4000; k++) {
            if (!skip || k % skip !== 0) result.push(Number((k * step).toPrecision(12)) || 0);
        }
        return result;
    }

    /** Lines closer than this many pixels are left out. */
    const MIN_GAP = 6;

    /**
     * The spacing of major and minor lines along each axis. Without a set
     * spacing, major lines are at the labels; a set spacing thins to every
     * 2nd, 5th, 10th… line while closer than the gap, and then has no minor
     * lines. Minor lines show only while far enough apart.
     */
    const gridSteps = $derived.by(() => {
        const base = gridSettings.step;
        const thinned = base != null && base * v.scale < MIN_GAP;
        const major =
            base == null
                ? labelStep
                : thinned
                  ? base * niceStep(MIN_GAP / (base * v.scale), 1)
                  : base;
        const parts = gridSettings.minor;
        const minor =
            !thinned && parts > 1 && (major / parts) * v.scale >= MIN_GAP ? major / parts : null;
        return { major, minor, parts };
    });

    /** Drags snap to the finest lines drawn (or that would be drawn). */
    const snapStep = $derived(gridSteps.minor ?? gridSteps.major);

    const gridLines = $derived.by(() => {
        if (!gridSettings.show) return { x: [], z: [], minorX: [], minorZ: [] };
        const [x0, z1] = toWorld(0, 0);
        const [x1, z0] = toWorld(width, height);
        const { major, minor, parts } = gridSteps;
        return {
            x: multiples(x0, x1, major),
            z: multiples(z0, z1, major),
            // Minor lines leave out where major ones are.
            minorX: minor ? multiples(x0, x1, minor, parts) : [],
            minorZ: minor ? multiples(z0, z1, minor, parts) : []
        };
    });

    async function addObject() {
        error = null;
        try {
            const parent = selectedGroupInfo?.id ?? selectedObject?.parent ?? null;
            await select(store.id, 'geometry', await appendObject(store, details, parent));
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    async function removeSelected() {
        error = null;
        try {
            const done = selectedObject
                ? await deleteObject(store, selectedObject)
                : selectedGroupInfo
                  ? await deleteGroup(store, selectedGroupInfo)
                  : false;
            if (done) await select(store.id, 'geometry', null);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    function keydown(event: KeyboardEvent) {
        cancelDrag(event);
        const editing = (event.target as HTMLElement | null)?.closest(
            'input, textarea, select, dialog'
        );
        if (editing || !inGeometry) return;
        // Lists handle their own arrows and prevent the default.
        const arrow = ARROWS[event.key];
        if (arrow && !event.defaultPrevented && !event.ctrlKey && !event.altKey && !event.metaKey)
            nudgeBy(event, arrow);
        if (
            (event.key === 'Delete' || event.key === 'Backspace') &&
            (selectedObject || selectedGroupInfo)
        ) {
            event.preventDefault();
            removeSelected();
        }
    }

    /**
     * The resize cursor along a handle's direction from the middle as the
     * screen shows it, so it turns, scales and mirrors with the frame.
     */
    function resizeCursor([dx, dy]: XZ): string {
        if (Math.hypot(dx, dy) < 1e-6) return 'cursor-move';
        const angle = ((((Math.atan2(-dy, dx) * 180) / Math.PI) % 180) + 180) % 180;
        if (angle < 22.5 || angle >= 157.5) return 'cursor-ew-resize';
        if (angle < 67.5) return 'cursor-nesw-resize';
        if (angle < 112.5) return 'cursor-ns-resize';
        return 'cursor-nwse-resize';
    }
</script>

{#snippet paint(
    mask: Mask,
    region: { x: number; y: number; width: number; height: number },
    fill: string
)}
    <g mask="url(#{mask.id})">
        <rect {...region} {fill} />
    </g>
{/snippet}

{#snippet chain(
    parts: Mask[],
    index: number,
    region: { x: number; y: number; width: number; height: number }
)}
    {#if index === parts.length}
        <rect {...region} fill="white" />
    {:else}
        <g mask="url(#{parts[index].id})">{@render chain(parts, index + 1, region)}</g>
    {/if}
{/snippet}

<!-- A mask per node of a boolean's body, white where the node is. -->
{#snippet maskDefs(mask: Mask, region: { x: number; y: number; width: number; height: number })}
    <mask id={mask.id} maskUnits="userSpaceOnUse" {...region}>
        {#if mask.kind === 'path'}
            <path d={mask.path} transform={mask.matrix} fill="white" fill-rule="nonzero" />
        {:else if mask.kind === 'union'}
            {#each mask.parts as part (part.id)}
                {@render paint(part, region, 'white')}
            {/each}
        {:else if mask.kind === 'subtract'}
            {#each mask.parts as part, index (part.id)}
                {@render paint(part, region, index ? 'black' : 'white')}
            {/each}
        {:else}
            {@render chain(mask.parts, 0, region)}
        {/if}
    </mask>
    {#if mask.kind !== 'path'}
        {#each mask.parts as part (part.id)}
            {@render maskDefs(part, region)}
        {/each}
    {/if}
{/snippet}

<svelte:window onkeydown={keydown} />

<!-- The view, with its mesh's status in a bar under it. -->
<div class="flex min-h-0 flex-1 flex-col">
    <div
        class="bg-inset relative min-h-0 flex-1 overflow-hidden select-none"
        bind:clientWidth={width}
        bind:clientHeight={height}>
        <svg
            bind:this={svg}
            {width}
            {height}
            class={['block touch-none', drag?.mode === 'pan' && 'cursor-grabbing']}
            role="application"
            aria-label="Geometry in the x–z plane"
            onpointerdown={(event) => {
                gridOpen = false;
                if (event.button === 1 || event.button === 0) startPan(event);
            }}
            onpointermove={moveDrag}
            onpointerup={endDrag}
            onpointercancel={endDrag}
            onpointerleave={() => (cursor = null)}>
            <defs>
                <marker
                    id="wave-arrow"
                    viewBox="0 0 8 8"
                    refX="7"
                    refY="4"
                    markerWidth="7"
                    markerHeight="7"
                    orient="auto-start-reverse">
                    <path d="M0 0 L8 4 L0 8 Z" class="fill-accent" />
                </marker>
            </defs>

            {#each gridLines.minorX as tick (tick)}
                <line
                    x1={px(tick)}
                    x2={px(tick)}
                    y1="0"
                    y2={height}
                    class="stroke-line opacity-40"
                    stroke-width="0.5" />
            {/each}
            {#each gridLines.minorZ as tick (tick)}
                <line
                    x1="0"
                    x2={width}
                    y1={pz(tick)}
                    y2={pz(tick)}
                    class="stroke-line opacity-40"
                    stroke-width="0.5" />
            {/each}
            {#each gridLines.x as tick (tick)}
                <line
                    x1={px(tick)}
                    x2={px(tick)}
                    y1="0"
                    y2={height}
                    class="stroke-line"
                    stroke-width="0.5" />
            {/each}
            {#each gridLines.z as tick (tick)}
                <line
                    x1="0"
                    x2={width}
                    y1={pz(tick)}
                    y2={pz(tick)}
                    class="stroke-line"
                    stroke-width="0.5" />
            {/each}

            {#if extent}
                <!-- The domain, filled with the background. -->
                <rect
                    role="button"
                    tabindex="-1"
                    aria-label="Domain"
                    class="outline-none"
                    x={px(extent.outer.x[0])}
                    y={pz(extent.outer.z[1])}
                    width={(extent.outer.x[1] - extent.outer.x[0]) * v.scale}
                    height={(extent.outer.z[1] - extent.outer.z[0]) * v.scale}
                    fill={cssColor(background, 0.25)}
                    ondblclick={() => select(store.id, 'domain', null)} />
                <rect
                    x={px(extent.box.x[0])}
                    y={pz(extent.box.z[1])}
                    width={(extent.box.x[1] - extent.box.x[0]) * v.scale}
                    height={(extent.box.z[1] - extent.box.z[0]) * v.scale}
                    fill="none"
                    class="stroke-line-strong [stroke-dasharray:2_3]"
                    pointer-events="none" />
            {/if}

            <!-- Later objects win, so they are drawn on top. -->
            <g transform={viewTransform}>
                {#each ghosts as ghost (ghost.key)}
                    <path
                        d={ghost.path}
                        transform={ghost.matrix}
                        fill="none"
                        vector-effect="non-scaling-stroke"
                        class="stroke-muted [stroke-dasharray:3_3]"
                        stroke-width="1"
                        pointer-events="none" />
                {/each}
                {#each objects.filter((drawn) => !hidden(drawn.id)) as drawn (drawn.key)}
                    {#if drawn.kind === 'object' && drawn.path}
                        {@const object = drawn.object}
                        <path
                            role="button"
                            tabindex="-1"
                            aria-label="Shape {drawn.name}"
                            d={drawn.path}
                            transform={drawn.matrix}
                            fill-rule="nonzero"
                            pointer-events={passes(object.id) ? 'none' : undefined}
                            fill={cssColor(drawn.fill, 0.8)}
                            vector-effect="non-scaling-stroke"
                            class={[
                                'outline-none',
                                inGeometry ? 'cursor-move' : 'cursor-pointer',
                                chosen(object.id) ? 'stroke-accent' : 'stroke-line-strong'
                            ]}
                            stroke-width={drawn.edges ? 0 : chosen(object.id) ? 2 : 1}
                            onpointerdown={(event) => {
                                if (inGeometry) pressObject(event, object);
                                else if (event.button === 0) {
                                    event.stopPropagation();
                                    select(store.id, 'geometry', object.id);
                                }
                            }}>
                            <title>
                                {`${drawn.name} · ${drawn.fill?.name ?? '?'}`}
                            </title>
                        </path>
                        {#if drawn.edges}
                            <path
                                d={drawn.edges}
                                transform={drawn.matrix}
                                fill="none"
                                vector-effect="non-scaling-stroke"
                                pointer-events="none"
                                class={chosen(object.id) ? 'stroke-accent' : 'stroke-line-strong'}
                                stroke-width={chosen(object.id) ? 2 : 1} />
                        {/if}
                    {:else if drawn.kind === 'boolean' && (drawn.loops || (drawn.mask && drawn.region))}
                        {@const selected = chosen(drawn.id)}
                        {#if !drawn.loops && drawn.mask && drawn.region}
                            <defs>{@render maskDefs(drawn.mask, drawn.region)}</defs>
                        {/if}
                        <g
                            role="button"
                            tabindex="-1"
                            aria-label="{kindLabels[drawn.node.kind]} {drawn.name}"
                            pointer-events={passes(drawn.id) ? 'none' : undefined}
                            class={['outline-none', inGeometry ? 'cursor-move' : 'cursor-pointer']}
                            onpointerdown={(event) => pressBoolean(event, drawn)}>
                            {#if drawn.loops}
                                <path
                                    d={drawn.loops}
                                    fill={cssColor(drawn.fill, 0.8)}
                                    fill-rule="evenodd"
                                    vector-effect="non-scaling-stroke"
                                    class={selected ? 'stroke-accent' : 'stroke-line-strong'}
                                    stroke-width={selected ? 2 : 1} />
                            {:else if drawn.mask && drawn.region}
                                {@render paint(drawn.mask, drawn.region, cssColor(drawn.fill, 0.8))}
                            {/if}
                            <title>
                                {`${drawn.name} · ${(drawn.node.kind === 'boolean' ? operationLabels[drawn.node.operation] : kindLabels[drawn.node.kind]).toLowerCase()} · ${drawn.fill?.name ?? '?'}`}
                            </title>
                        </g>
                        <!-- Its operands' outlines, faint: where it was cut or joined. -->
                        {#each drawn.outlines as line, index (index)}
                            <path
                                d={line.path}
                                transform={line.matrix}
                                fill="none"
                                vector-effect="non-scaling-stroke"
                                pointer-events="none"
                                class={[
                                    selected ? 'stroke-accent' : 'stroke-line-strong',
                                    '[stroke-dasharray:3_3]'
                                ]}
                                stroke-width={selected ? 1.5 : 1}
                                opacity={selected ? 1 : 0.6} />
                        {/each}
                    {/if}
                {/each}
                <!-- Sheets: segments on the plane, drawn over the objects. -->
                {#each shownConductors(details).filter(({ node }) => !hidden(node.id)) as { node, pieces } (node.id)}
                    {@const fill = details.materials.find(
                        (m) => m.id === conductorMaterial(details, node)
                    )}
                    {@const selected = inGeometry && chosen(node.id)}
                    {#each pieces as [a, b], index (index)}
                        <line
                            role="button"
                            tabindex="-1"
                            aria-label="Sheet {node.name}"
                            x1={a[0]}
                            y1={-a[2]}
                            x2={b[0]}
                            y2={-b[2]}
                            stroke={selected ? undefined : cssColor(fill, 1)}
                            class={['cursor-pointer outline-none', selected && 'stroke-accent']}
                            stroke-width={selected ? 4 : 3}
                            stroke-linecap="round"
                            vector-effect="non-scaling-stroke"
                            onpointerdown={(event) => {
                                if (event.button !== 0) return;
                                event.stopPropagation();
                                select(store.id, 'geometry', node.id);
                            }}>
                            <title>{`${node.name} · sheet · ${fill?.name ?? '?'}`}</title>
                        </line>
                    {/each}
                {/each}
            </g>

            {#if mesh}
                {@const [x0, x1] = [mesh.x[0], mesh.x[mesh.x.length - 1]]}
                {@const [z0, z1] = [mesh.z[0], mesh.z[mesh.z.length - 1]]}
                {@const [ex, ez] = [mesh.extentX, mesh.extentZ]}
                <g pointer-events="none">
                    <!-- The PML around the extent. -->
                    {#each [[x0, ex[0], z0, z1], [ex[1], x1, z0, z1], [ex[0], ex[1], z0, ez[0]], [ex[0], ex[1], ez[1], z1]] as [a, b, c, d], index (index)}
                        {#if b > a && d > c}
                            <rect
                                x={px(a)}
                                y={pz(d)}
                                width={(b - a) * v.scale}
                                height={(d - c) * v.scale}
                                class="fill-warn/10" />
                        {/if}
                    {/each}
                    {#each mesh.patches as patch, index (index)}
                        <rect
                            x={px(patch.x[0])}
                            y={pz(patch.z[1])}
                            width={(patch.x[1] - patch.x[0]) * v.scale}
                            height={(patch.z[1] - patch.z[0]) * v.scale}
                            class={patchStyle[patch.resolution]} />
                    {/each}
                    <path
                        d={drawnNodes(mesh.x, v.scale)
                            .map((x) => `M${px(x)} ${pz(z1)}V${pz(z0)}`)
                            .join('') +
                            drawnNodes(mesh.z, v.scale)
                                .map((z) => `M${px(x0)} ${pz(z)}H${px(x1)}`)
                                .join('')}
                        class="stroke-fg/30"
                        stroke-width="1"
                        fill="none" />
                </g>
            {/if}

            {#if extent}
                {#each faceKeys as face (face)}
                    {@const boundary = details.domain.boundaries[face] ?? 'open'}
                    <line
                        {...faceLine(face, extent.outer)}
                        class={faceStyles[boundary].style}
                        pointer-events="none">
                        <title>{face.replace('_', ' ')}: {faceStyles[boundary].label}</title>
                    </line>
                {/each}
            {/if}

            {#each sources as source (source.id)}
                <g
                    role="button"
                    tabindex="-1"
                    aria-label="Excitation {source.name}"
                    class="cursor-pointer outline-none"
                    onpointerdown={(event) => {
                        if (event.button !== 0) return;
                        event.stopPropagation();
                        select(store.id, 'excitations', source.id);
                    }}>
                    {#if source.port}
                        {@const [dx, dy] = [source.nx * BRACKET, source.ny * BRACKET]}
                        <polyline
                            points="{source.x1 + dx},{source.y1 +
                                dy} {source.x1},{source.y1} {source.x2},{source.y2} {source.x2 +
                                dx},{source.y2 + dy}"
                            fill="none"
                            class="stroke-accent"
                            stroke-width={source.id === selectedExcitation ? 4 : 2.5} />
                        <text
                            x={(source.x1 + source.x2) / 2 + source.nx * 10 + 4}
                            y={(source.y1 + source.y2) / 2 + source.ny * 10 - 4}
                            class="fill-accent text-[11px]">
                            {source.name}
                        </text>
                    {:else}
                        <line
                            x1={source.x1}
                            y1={source.y1}
                            x2={source.x2}
                            y2={source.y2}
                            class="stroke-accent"
                            stroke-width={source.id === selectedExcitation ? 3 : 2}
                            marker-end="url(#wave-arrow)" />
                        <text x={source.x1 + 4} y={source.y1 - 4} class="fill-accent text-[11px]">
                            {source.name}
                        </text>
                    {/if}
                    <title>{source.name}</title>
                </g>
            {/each}

            {#each loadMarks as mark (mark.key)}
                {@const color = mark.chosen ? undefined : (mark.color ?? undefined)}
                {@const tone = mark.chosen ? 'stroke-accent' : mark.color ? '' : 'stroke-fg'}
                {@const toneFill = mark.chosen ? 'fill-accent' : mark.color ? '' : 'fill-fg'}
                <g
                    role="button"
                    tabindex="-1"
                    aria-label="{mark.load.section === 'elements' ? 'Element' : 'Excitation'} {mark
                        .load.name}"
                    class="cursor-pointer outline-none"
                    style:pointer-events={ui
                        .clickThroughDevices(store.id)
                        .includes(`${mark.load.section}/${mark.load.id}`)
                        ? 'none'
                        : undefined}
                    onpointerdown={(event) => {
                        if (event.button !== 0) return;
                        event.stopPropagation();
                        select(store.id, mark.load.section, mark.load.id);
                    }}>
                    <title>{mark.load.name}{mark.across ? ' (along y)' : ''}</title>
                    {#if mark.across}
                        <g transform="translate({mark.x},{mark.y - 22})">
                            <rect
                                x={-GLYPH * 0.5}
                                y={-9}
                                width={GLYPH}
                                height={18}
                                rx="4"
                                class="fill-panel/80" />
                            <path
                                d={mark.stroke}
                                fill="none"
                                stroke={color}
                                class={tone}
                                stroke-width="1.5"
                                stroke-linejoin="round" />
                            <path d={mark.fill} fill={color} class={toneFill} />
                        </g>
                        <circle
                            cx={mark.x}
                            cy={mark.y}
                            r="7"
                            fill="transparent"
                            stroke={color}
                            class={tone}
                            stroke-width="1.5" />
                        {#if mark.way === 1}
                            <path
                                d="M{mark.x - 4.5},{mark.y - 4.5} L{mark.x + 4.5},{mark.y +
                                    4.5} M{mark.x + 4.5},{mark.y - 4.5} L{mark.x - 4.5},{mark.y +
                                    4.5}"
                                stroke={color}
                                class={tone}
                                stroke-width="1.5" />
                        {:else if mark.way === -1}
                            <circle cx={mark.x} cy={mark.y} r="2" fill={color} class={toneFill} />
                        {/if}
                    {:else}
                        {#each mark.paths as path, k (k)}
                            <polyline
                                points={path.map(([x, y]) => `${x},${y}`).join(' ')}
                                fill="none"
                                class={mark.chosen ? 'stroke-accent' : 'stroke-muted'}
                                stroke-width="1.5" />
                        {/each}
                        <g transform="translate({mark.x},{mark.y}) rotate({mark.angle})">
                            <rect
                                x={-mark.length / 2}
                                y={-mark.length * 0.22}
                                width={mark.length}
                                height={mark.length * 0.44}
                                fill="transparent" />
                            <path
                                d={mark.stroke}
                                fill="none"
                                stroke={color}
                                class={tone}
                                stroke-width="2"
                                stroke-linejoin="round" />
                            <path d={mark.fill} fill={color} class={toneFill} />
                        </g>
                        {#each mark.terminals as [x, y], k (k)}
                            <circle cx={x} cy={y} r="3.5" fill={color} class={toneFill} />
                        {/each}
                    {/if}
                </g>
            {/each}

            {#snippet integralMark(mark: OutputMark, name: string, aria: string)}
                <g aria-label={aria} pointer-events="none">
                    {#if mark.type === 'point'}
                        <circle cx={mark.x} cy={mark.y} r="4" class="fill-accent" />
                    {:else if mark.type === 'region'}
                        <rect
                            x={mark.x}
                            y={mark.y}
                            width={mark.width}
                            height={mark.height}
                            fill="none"
                            class="stroke-accent [stroke-dasharray:5_3]"
                            stroke-width="1.5" />
                    {:else if mark.type === 'path'}
                        <polyline
                            points={mark.points.map((p) => p.join(',')).join(' ')}
                            fill="none"
                            class="stroke-accent"
                            stroke-width="2"
                            marker-end="url(#wave-arrow)" />
                        <circle
                            cx={mark.points[0][0]}
                            cy={mark.points[0][1]}
                            r="3"
                            class="fill-accent" />
                    {:else}
                        {@const [a, b] = [mark.points[0], mark.points[1]]}
                        <polygon
                            points={mark.points.map((p) => p.join(',')).join(' ')}
                            fill="none"
                            class="stroke-accent"
                            stroke-width="2" />
                        <line
                            x1={a[0]}
                            y1={a[1]}
                            x2={(a[0] + b[0]) / 2}
                            y2={(a[1] + b[1]) / 2}
                            class="stroke-accent"
                            stroke-width="2"
                            marker-end="url(#wave-arrow)" />
                    {/if}
                    <text
                        x={markLabel(mark)[0] + 6}
                        y={markLabel(mark)[1] - 6}
                        class="fill-accent text-[11px]">
                        {name}
                    </text>
                </g>
            {/snippet}

            {#if outputMark && selectedOutput}
                {@render integralMark(
                    outputMark,
                    selectedOutput.name,
                    `Output ${selectedOutput.name}`
                )}
            {/if}
            {#each portMarks as { mark, label } (label)}
                {@render integralMark(mark, label, label)}
            {/each}

            {#if gizmo && node}
                {@const target = node}
                <g aria-label="Transform {target.name}">
                    <polygon
                        role="button"
                        tabindex="-1"
                        aria-label="Move {target.name}"
                        points={gizmo.frame}
                        fill="transparent"
                        class="stroke-accent cursor-move outline-none [stroke-dasharray:4_3]"
                        stroke-width="1"
                        onpointerdown={(event) => {
                            if (event.button === 0) startEdit(event, 'move', target);
                        }} />
                    <line
                        x1={gizmo.top[0]}
                        y1={gizmo.top[1]}
                        x2={gizmo.knob[0]}
                        y2={gizmo.knob[1]}
                        class="stroke-accent"
                        pointer-events="none" />
                    <circle
                        role="button"
                        tabindex="-1"
                        aria-label="Rotate {target.name}"
                        cx={gizmo.knob[0]}
                        cy={gizmo.knob[1]}
                        r="5"
                        class="fill-panel stroke-accent cursor-grab outline-none"
                        stroke-width="1.5"
                        onpointerdown={(event) => {
                            if (event.button === 0) startEdit(event, 'rotate', target);
                        }}>
                        <title>Rotate about the pivot; Shift: 15° steps</title>
                    </circle>
                    {#each gizmo.handles as handle (handle.key)}
                        <rect
                            role="button"
                            tabindex="-1"
                            aria-label="Scale {target.name}"
                            x={handle.screen[0] - 4}
                            y={handle.screen[1] - 4}
                            width="8"
                            height="8"
                            class={['fill-panel stroke-accent outline-none', handle.cursor]}
                            stroke-width="1.5"
                            onpointerdown={(event) => {
                                if (event.button === 0) startEdit(event, 'scale', target, handle);
                            }}>
                            <title>Scale about the pivot; Shift: keep proportions</title>
                        </rect>
                    {/each}
                    <g class="stroke-accent" pointer-events="none" stroke-width="1.5">
                        <circle cx={gizmo.pivot[0]} cy={gizmo.pivot[1]} r="3" fill="none" />
                        <line
                            x1={gizmo.pivot[0] - 7}
                            x2={gizmo.pivot[0] + 7}
                            y1={gizmo.pivot[1]}
                            y2={gizmo.pivot[1]} />
                        <line
                            x1={gizmo.pivot[0]}
                            x2={gizmo.pivot[0]}
                            y1={gizmo.pivot[1] - 7}
                            y2={gizmo.pivot[1] + 7} />
                    </g>
                </g>
            {/if}

            {#if snapMark}
                {@const [sx, sy] = screen(snapMark.at)}
                {#if snapMark.kind === 'point'}
                    <rect
                        x={sx - 5}
                        y={sy - 5}
                        width="10"
                        height="10"
                        class="stroke-warn fill-none"
                        stroke-width="1.5"
                        pointer-events="none" />
                {:else}
                    <path
                        d="M {sx - 5} {sy - 5} L {sx + 5} {sy + 5} M {sx - 5} {sy + 5} L {sx +
                            5} {sy - 5}"
                        class="stroke-warn"
                        stroke-width="1.5"
                        pointer-events="none" />
                {/if}
            {/if}

            <!-- Grid values along the bottom and the left. -->
            {#each grid.x as tick (tick)}
                <text
                    x={px(tick) + 3}
                    y={height - 6}
                    class="fill-muted text-[10px] tabular-nums"
                    pointer-events="none">
                    {formatNumber(tick)}
                </text>
            {/each}
            {#each grid.z as tick (tick)}
                <text
                    x="4"
                    y={pz(tick) - 3}
                    class="fill-muted text-[10px] tabular-nums"
                    pointer-events="none">
                    {formatNumber(tick)}
                </text>
            {/each}
        </svg>

        <div
            class="text-faint pointer-events-none absolute bottom-5 left-2 text-[10px] tabular-nums">
            {#if cursor}
                x {formatAt(cursor[0], niceStep(1 / v.scale, 1))} · z {formatAt(
                    cursor[1],
                    niceStep(1 / v.scale, 1)
                )}
                {unit}
            {:else}
                x → · z ↑ · {unit}
            {/if}
        </div>

        <div class="absolute top-1.5 right-1.5 flex flex-col gap-1">
            <button
                type="button"
                class="btn btn-ghost btn-sm bg-panel/80 size-7 px-0"
                title="Add a shape"
                aria-label="Add a shape"
                onclick={addObject}>
                <Icon icon={plus} class="size-3.5" />
            </button>
            <button
                type="button"
                class="btn btn-ghost btn-sm bg-panel/80 size-7 px-0"
                title="Fit the domain in the view"
                aria-label="Fit the view"
                onclick={() => {
                    placed = false;
                    fit();
                }}>
                <Icon icon={scan} class="size-3.5" />
            </button>
            <button
                type="button"
                class={['btn btn-ghost btn-sm bg-panel/80 size-7 px-0', gridOpen && 'text-accent']}
                title="Grid"
                aria-label="Grid settings"
                aria-expanded={gridOpen}
                onclick={() => (gridOpen = !gridOpen)}>
                <Icon icon={gridIcon} class="size-3.5" />
            </button>
            <button
                type="button"
                class={[
                    'btn btn-ghost btn-sm bg-panel/80 size-7 px-0',
                    gridSettings.snapGrid ? 'text-accent' : 'text-faint'
                ]}
                title="Ctrl snaps to the grid: {gridSettings.snapGrid ? 'on' : 'off'}"
                aria-label="Snap to the grid"
                aria-pressed={gridSettings.snapGrid}
                onclick={() => setGrid({ snapGrid: !gridSettings.snapGrid })}>
                <Icon icon={gridSnapIcon} class="size-3.5" />
            </button>
            <button
                type="button"
                class={[
                    'btn btn-ghost btn-sm bg-panel/80 size-7 px-0',
                    gridSettings.snapObjects ? 'text-accent' : 'text-faint'
                ]}
                title="Ctrl snaps to other shapes' corners and edges: {gridSettings.snapObjects
                    ? 'on'
                    : 'off'}"
                aria-label="Snap to shapes"
                aria-pressed={gridSettings.snapObjects}
                onclick={() => setGrid({ snapObjects: !gridSettings.snapObjects })}>
                <Icon icon={magnet} class="size-3.5" />
            </button>
            {#if section === 'geometry'}
                <button
                    type="button"
                    class={[
                        'btn btn-ghost btn-sm bg-panel/80 size-7 px-0',
                        meshes.setting.show && 'text-accent'
                    ]}
                    title={!details.setups.length
                        ? 'Add a setup to see the mesh its mesher makes'
                        : meshes.setting.show
                          ? 'Hide the mesh'
                          : 'Show the mesh a setup’s mesher makes of the model: amber cells are coarse, red ones poor'}
                    aria-label="Mesh"
                    aria-pressed={meshes.setting.show}
                    disabled={!details.setups.length}
                    onclick={meshes.toggle}>
                    <Icon icon={gridLinesIcon} class="size-3.5" />
                </button>
                {#if meshes.setting.show && meshes.setupId != null}
                    <MeshPicker
                        {store}
                        loader={meshes}
                        summary={mesh
                            ? `${mesh.cells[0]} × ${mesh.cells[1]} cells, ${short(mesh.sizes[0])}–${short(mesh.sizes[1])} ${unit} · fewest ${short(mesh.fewest)} per wavelength`
                            : null} />
                {/if}
            {/if}
            {#if selectedObject || selectedGroupInfo}
                <button
                    type="button"
                    class="btn btn-ghost btn-sm bg-panel/80 text-danger size-7 px-0"
                    title="Delete ‘{(selectedObject ?? selectedGroupInfo)!.name}’"
                    aria-label="Delete the selection"
                    onclick={removeSelected}>
                    <Icon icon={trash} class="size-3.5" />
                </button>
            {/if}
        </div>

        {#if gridOpen}
            <div
                class="bg-panel border-line absolute top-1.5 right-10 grid w-56 gap-2 rounded-md border p-2.5 text-xs shadow">
                <label class="flex items-center gap-2">
                    <input
                        type="checkbox"
                        checked={gridSettings.show}
                        onchange={(event) => setGrid({ show: event.currentTarget.checked })} />
                    Show the grid
                </label>
                <label class="grid gap-1">
                    <span class="label">Spacing ({unit})</span>
                    <input
                        type="number"
                        class="control"
                        min="0"
                        step="any"
                        placeholder="from the zoom"
                        value={gridSettings.step ?? ''}
                        onchange={(event) => {
                            const value = event.currentTarget.valueAsNumber;
                            setGrid({ step: Number.isFinite(value) && value > 0 ? value : null });
                        }} />
                </label>
                <label class="grid gap-1">
                    <span class="label">Minor lines: parts per spacing</span>
                    <input
                        type="number"
                        class="control"
                        min="1"
                        max="20"
                        step="1"
                        value={gridSettings.minor}
                        onchange={(event) =>
                            setGrid({ minor: event.currentTarget.valueAsNumber })} />
                </label>
                <p class="text-muted">
                    With Ctrl, drags snap to the finest lines shown and scale in steps of 0.05. An
                    empty spacing follows the zoom; 1 part means no minor lines. Kept per project in
                    this browser.
                </p>
            </div>
        {/if}

        {#if inGeometry && (selectedObject || selectedGroupInfo) && width > 640}
            <div class="text-faint pointer-events-none absolute top-2 left-2 text-[11px]">
                Drag to move · handles scale (Shift: in proportion) · the knob rotates (Shift: 15°)
                · Ctrl snaps moves, handles and turns · arrows nudge (Shift: more) · Esc cancels
            </div>
        {/if}

        {#if error}
            <button
                type="button"
                class="bg-panel border-line text-danger absolute bottom-2 left-1/2 -translate-x-1/2 rounded-md border px-2 py-0.5 text-xs shadow"
                title="Dismiss"
                onclick={() => (error = null)}>
                {error}
            </button>
        {/if}
    </div>
</div>
