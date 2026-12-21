<script lang="ts" module>
    /** Each project's camera, kept while sections change: orthographic
     * ones with the half height they show. */
    const views = new Map<
        string,
        { position: number[]; target: number[]; orthographic?: boolean; half?: number }
    >();
</script>

<script lang="ts">
    import { withPlacedLoads } from '$lib/anchors';
    import { page } from '$app/state';
    import { onMount, untrack } from 'svelte';
    import * as THREE from 'three';
    import { labeledAxes } from '$lib/axes3d';
    import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
    import Icon from '@iconify/svelte';
    import scan from '@iconify-icons/lucide/scan';
    import locate from '@iconify-icons/lucide/locate-fixed';
    import eye from '@iconify-icons/lucide/eye';
    import boxIcon from '@iconify-icons/lucide/box';
    import axisIcon from '@iconify-icons/lucide/axis-3d';
    import ViewCube from './ViewCube.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import gridLinesIcon from '@iconify-icons/lucide/grid-lines';
    import type { Boundary, ExprInfo, Face, PointExprInfo } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { constant } from '$lib/geometry';
    import {
        axisIndex,
        extent3d,
        objectWorld3,
        placedBodies,
        solid,
        unionSolids,
        treeSolids,
        type Box3,
        type Vec3
    } from '$lib/solids';
    import { featureEdges, geometryOf, matrixOf, treeGeometry } from '$lib/solidMeshes';
    import { conductorMaterial, nodeMaps, shownConductors } from '$lib/conductors';
    import { boardView, loadBoards } from '$lib/boards.svelte';
    import { isBoard } from '$lib/boards';
    import { loadMeshes, meshView } from '$lib/meshes.svelte';
    import { loadBevels, bevelView } from '$lib/booleanBevels.svelte';
    import { beveledSurface } from '$lib/booleanBevels';
    import { isMesh, meshScale } from '$lib/meshes';
    import { isOperand, kindLabel } from '$lib/nodes';
    import { nodeBox } from '$lib/nodeBounds';
    import { isWithin } from '$lib/tree';
    import { ancestors } from '$lib/transform';
    import { formatNumber, lengthUnits } from '$lib/units';
    import { select, selectGroup, selectedGroup, selectedId } from '$lib/selection';
    import { meshView3d } from '$lib/meshView';
    import { currentLoop, voltagePath, type MeshLines } from '$lib/integrals';
    import { portLines } from '$lib/excitations';
    import { loadMesh } from '$lib/state/meshLoader.svelte';
    import MeshPicker from './MeshPicker.svelte';

    let { store }: { store: ProjectStore } = $props();

    // Loads where the geometry puts them.
    const details = $derived(withPlacedLoads(store.details!));
    const unit = $derived(lengthUnits[details.units.length]);
    const section = $derived(page.params.section);
    const selected = $derived(selectedId());
    const extent = $derived(extent3d(details));
    const bodies = $derived(placedBodies(details));
    const ghosts = $derived(placedBodies(details, undefined, true));
    /** The selected object or boolean, in Geometry. */
    const selectedNode = $derived(selectedGroup() ?? selected);
    /** Whether a node is the selected one or inside the selected group. */
    const chosen = (id: number) => selectedNode != null && isWithin(details, id, selectedNode);

    let host: HTMLDivElement;
    let width = $state(800);
    let height = $state(500);
    /** Objects drawn see-through, to show what lies inside others. */
    let seeThrough = $state(false);
    /** The nodes hidden in the views, with what they hold. */
    const hiddenNodes = $derived(ui.hidden(store.id));
    const hidden = (id: number) => hiddenNodes.some((node) => isWithin(details, id, node));
    let showAxes = $state(true);

    // The mesh a setup's mesher makes, drawn on a plane normal to an axis.
    const meshes = loadMesh(() => store, meshView3d);
    const mesh = $derived(meshes.mesh);
    const AXES = ['x', 'y', 'z'] as const;
    const planeNames = { x: 'yz', y: 'xz', z: 'xy' } as const;
    let meshNormal = $state<'x' | 'y' | 'z'>('z');
    let meshIndex = $state<number | null>(null);
    const meshLines = $derived(mesh ? mesh.lines[axisIndex[meshNormal]] : []);
    const planeIndex = $derived(
        Math.min(
            Math.max(meshIndex ?? Math.floor(meshLines.length / 2), 0),
            Math.max(meshLines.length - 1, 0)
        )
    );
    /** Three significant digits: enough to compare meshes while tuning. */
    const short = (value: number) => formatNumber(Number(value.toPrecision(3)));
    const planeLabel = (index: number) =>
        `${meshNormal} = ${short(meshLines[index] ?? 0)} ${unit} · line ${index + 1} of ${meshLines.length}`;
    /** As wide as the longest label, so the slider keeps still while it moves. */
    const planeLabelWidth = $derived(
        Math.max(0, ...meshLines.map((_, index) => planeLabel(index).length))
    );

    /** Until the camera is turned, panned or zoomed, it follows the canvas size. */
    let placed = untrack(() => views.has(store.id));

    let renderer: THREE.WebGLRenderer | null = null;
    const FOV = 35;
    const TAN_HALF = Math.tan((FOV * Math.PI) / 360);
    let perspective: THREE.PerspectiveCamera | null = null;
    let parallel: THREE.OrthographicCamera | null = null;
    /** The one in use. */
    let camera: THREE.PerspectiveCamera | THREE.OrthographicCamera | null = null;
    let orthographic = $state(untrack(() => views.get(store.id)?.orthographic ?? false));
    /** World to view rotation, for the view cube. */
    let turn = $state<number[]>(new THREE.Matrix4().elements);
    let controls: OrbitControls | null = null;
    const scene = new THREE.Scene();
    let content = new THREE.Group();
    /** The mesh plane, apart from `content`, so moving it redraws only it. */
    let meshLayer = new THREE.Group();
    /** The side of the mesh plane the cut keeps: −1 below it, 1 above. */
    let meshSide = 1;
    scene.add(content);
    scene.add(new THREE.HemisphereLight(0xffffff, 0x666677, 2.2));
    const sun = new THREE.DirectionalLight(0xffffff, 1.4);
    sun.position.set(0.6, -1, 1.4);
    scene.add(sun);

    const render = () => {
        if (!renderer || !camera) return;
        camera.updateMatrixWorld();
        turn = camera.matrixWorldInverse.clone().setPosition(0, 0, 0).elements;
        const planes = slice();
        // The cells shown are those on the kept side, which turns with the camera.
        const side = planes.length
            ? Math.sign(planes[0].normal.getComponent(axisIndex[meshNormal]))
            : 0;
        if (side && side !== meshSide) {
            meshSide = side;
            buildMesh();
        }
        renderer.clippingPlanes = planes;
        if (!planes.length) {
            renderer.render(scene, camera);
            return;
        }
        // The mesh plane lies on the cut, where float error would clip its
        // lines here and there: it is drawn after, uncut.
        meshLayer.visible = false;
        renderer.render(scene, camera);
        meshLayer.visible = true;
        renderer.clippingPlanes = [];
        renderer.autoClear = false;
        renderer.render(meshLayer, camera);
        renderer.autoClear = true;
    };

    /** With the mesh shown, the half on the camera's side of its plane is cut
     * away, to show the geometry where the mesh cuts it. */
    function slice(): THREE.Plane[] {
        if (!mesh || !camera || !meshes.setting.show) return [];
        const n = axisIndex[meshNormal];
        const at = mesh.lines[n][planeIndex];
        if (at == null) return [];
        // Kept: the side away from the camera, and the plane itself.
        const side = camera.position.getComponent(n) >= at ? -1 : 1;
        const normal = new THREE.Vector3().setComponent(n, side);
        // Faces lying on the plane, such as a board's under its traces, stay
        // whole: float error at the cut would clip them in specks.
        const box = extent?.outer;
        const span = box ? Math.max(...[0, 1, 2].map((i) => box.max[i] - box.min[i])) : 1;
        const near = mesh.lines[n]
            .filter((line) => line !== at)
            .reduce((gap, line) => Math.min(gap, Math.abs(line - at)), Infinity);
        const slack = Math.min(1e-4 * Math.max(span, Math.abs(at)), 0.1 * near);
        return [new THREE.Plane(normal, -side * at + slack)];
    }

    // ---- Building the scene from the project.

    function themeColor(name: string): THREE.Color {
        const css = getComputedStyle(host).getPropertyValue(name).trim();
        const color = new THREE.Color();
        // Theme colors may be in a space three cannot parse; a canvas can.
        const context = document.createElement('canvas').getContext('2d')!;
        context.fillStyle = css || '#888';
        color.setStyle(context.fillStyle);
        return color;
    }

    const value = (info: ExprInfo | undefined | null) => (info ? constant(info.value) : null);

    function pointOf(p: PointExprInfo | undefined | null): THREE.Vector3 | null {
        const [x, y, z] = [value(p?.x), value(p?.y), value(p?.z)];
        return x == null || y == null || z == null ? null : new THREE.Vector3(x, y, z);
    }

    function boxLines(box: Box3, color: THREE.Color, dashed = false): THREE.LineSegments {
        const size = [0, 1, 2].map((i) => Math.max(box.max[i] - box.min[i], 1e-9));
        const geometry = new THREE.EdgesGeometry(new THREE.BoxGeometry(size[0], size[1], size[2]));
        geometry.translate(...([0, 1, 2].map((i) => (box.min[i] + box.max[i]) / 2) as Vec3));
        const material = dashed
            ? new THREE.LineDashedMaterial({ color, dashSize: 0, gapSize: 0 })
            : new THREE.LineBasicMaterial({ color });
        const lines = new THREE.LineSegments(geometry, material);
        if (dashed && material instanceof THREE.LineDashedMaterial) {
            const span = Math.max(...size);
            material.dashSize = span / 60;
            material.gapSize = span / 80;
            lines.computeLineDistances();
        }
        return lines;
    }

    /** A face of `box` as a flat quad. */
    function faceQuad(box: Box3, face: Face, material: THREE.Material): THREE.Mesh {
        const axis = axisIndex[face[0] as 'x' | 'y' | 'z'];
        const at = face.endsWith('min') ? box.min[axis] : box.max[axis];
        const [a, b] = [0, 1, 2].filter((i) => i !== axis);
        const corner = (u: number, v: number) => {
            const p: Vec3 = [0, 0, 0];
            p[axis] = at;
            p[a] = u ? box.max[a] : box.min[a];
            p[b] = v ? box.max[b] : box.min[b];
            return p;
        };
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute(
            'position',
            new THREE.Float32BufferAttribute(
                [
                    corner(0, 0),
                    corner(1, 0),
                    corner(1, 1),
                    corner(0, 0),
                    corner(1, 1),
                    corner(0, 1)
                ].flat(),
                3
            )
        );
        return new THREE.Mesh(geometry, material);
    }

    const faces: Face[] = ['x_min', 'x_max', 'y_min', 'y_max', 'z_min', 'z_max'];
    const wallColors: Partial<Record<Boundary, number>> = {
        electric: 0x8a94a6,
        magnetic: 0xb07ad8,
        periodic: 0x4fb3a9
    };
    const walls = $derived(
        [...new Set(faces.map((face) => details.domain.boundaries[face]))].filter(
            (boundary): boundary is Boundary => !!boundary && boundary !== 'open'
        )
    );

    function dispose(group: THREE.Object3D) {
        group.traverse((node) => {
            const drawn = node as THREE.Mesh;
            drawn.geometry?.dispose();
            const materials = drawn.material;
            if (Array.isArray(materials)) materials.forEach((m) => m.dispose());
            else materials?.dispose();
        });
    }

    /** Object meshes by object id, for picking. */
    let pickable: THREE.Mesh[] = [];

    function buildMesh() {
        if (!host) return;
        scene.remove(meshLayer);
        dispose(meshLayer);
        meshLayer = new THREE.Group();
        scene.add(meshLayer);
        if (mesh) addMesh(meshLayer);
    }

    function build() {
        if (!host) return;
        scene.remove(content);
        dispose(content);
        content = new THREE.Group();
        scene.add(content);
        pickable = [];
        const accent = themeColor('--color-accent');
        const line = themeColor('--color-line-strong');
        const fg = themeColor('--color-fg');
        scene.background = themeColor('--color-inset');

        const inGeometry = section === 'geometry';
        // The copies a mask leaves out, as faint edges.
        for (const { tree } of ghosts) {
            for (const part of treeSolids(tree)) {
                let geometry: THREE.BufferGeometry;
                try {
                    geometry = geometryOf(part.solid);
                } catch {
                    continue;
                }
                const edges = new THREE.LineSegments(
                    new THREE.EdgesGeometry(geometry, 25),
                    new THREE.LineBasicMaterial({ color: fg, transparent: true, opacity: 0.3 })
                );
                geometry.dispose();
                edges.matrixAutoUpdate = false;
                edges.matrix.copy(matrixOf(part.world));
                content.add(edges);
            }
        }
        // A beveled boolean as the server rounds it, every copy at once.
        const beveledDrawn = new Set<number>();
        for (const { node, material: fill, tree } of bodies) {
            const surface = node.kind === 'boolean' ? beveledSurface(details, node) : null;
            if (hidden(node.id) || (surface && beveledDrawn.has(node.id))) continue;
            const material = details.materials.find((m) => m.id === fill);
            const { r, g, b, a } = material?.rgba ?? { r: 160, g: 160, b: 160, a: 255 };
            const isSelected = inGeometry && chosen(node.id);
            const opacity = (seeThrough ? 0.3 : 1) * (a / 255);
            // A boolean's surface comes out where it is; an object's, and
            // each of a union of copies, in its own frame.
            const pieces: [THREE.BufferGeometry, THREE.Matrix4][] = [];
            try {
                const parts = surface ? null : unionSolids(tree);
                if (surface) {
                    beveledDrawn.add(node.id);
                    const geometry = new THREE.BufferGeometry();
                    geometry.setAttribute(
                        'position',
                        new THREE.BufferAttribute(new Float32Array(surface.vertices), 3)
                    );
                    geometry.setIndex(surface.triangles);
                    geometry.computeVertexNormals();
                    pieces.push([geometry, new THREE.Matrix4()]);
                } else if (parts)
                    for (const part of parts)
                        pieces.push([geometryOf(part.solid), matrixOf(part.world)]);
                else pieces.push([treeGeometry(tree), new THREE.Matrix4()]);
            } catch {
                continue;
            }
            for (const [geometry, world] of pieces) {
                const mesh = new THREE.Mesh(
                    geometry,
                    new THREE.MeshStandardMaterial({
                        color: new THREE.Color(`rgb(${r}, ${g}, ${b})`),
                        emissive: isSelected ? accent : new THREE.Color(0),
                        emissiveIntensity: isSelected ? 0.8 : 0,
                        transparent: opacity < 1,
                        opacity,
                        depthWrite: opacity >= 1,
                        side: THREE.DoubleSide,
                        roughness: 0.75,
                        metalness: 0.05,
                        polygonOffset: true,
                        polygonOffsetFactor: 1,
                        polygonOffsetUnits: 1
                    })
                );
                const edges = new THREE.LineSegments(
                    surface ? featureEdges(geometry, 25) : new THREE.EdgesGeometry(geometry, 25),
                    new THREE.LineBasicMaterial({
                        color: isSelected ? accent : fg,
                        transparent: !isSelected,
                        opacity: isSelected ? 1 : 0.25
                    })
                );
                for (const drawn of [mesh, edges]) {
                    drawn.matrixAutoUpdate = false;
                    drawn.matrix.copy(world);
                    if (isSelected) drawn.renderOrder = 2;
                    content.add(drawn);
                }
                mesh.userData.id = node.id;
                mesh.userData.kind = node.kind;
                pickable.push(mesh);
            }
        }
        if (inGeometry) addChosenOperands(accent);

        addConductors(inGeometry, accent, fg);
        addBoards(inGeometry, accent);
        addMeshNodes(inGeometry, accent, fg);

        if (extent) {
            content.add(boxLines(extent.outer, line, true));
            for (const face of faces) {
                const boundary = details.domain.boundaries[face];
                const color = boundary && wallColors[boundary];
                if (color == null) continue;
                content.add(
                    faceQuad(
                        extent.outer,
                        face,
                        new THREE.MeshBasicMaterial({
                            color,
                            transparent: true,
                            opacity: 0.12,
                            depthWrite: false,
                            side: THREE.DoubleSide
                        })
                    )
                );
            }
            const span = Math.max(
                ...[0, 1, 2].map((i) => extent.outer.max[i] - extent.outer.min[i])
            );
            if (showAxes) {
                const axes = labeledAxes(span * 0.12);
                axes.position.set(...extent.outer.min);
                content.add(axes);
            }
        }

        buildMesh();
        if (section === 'excitations') addExcitation(accent);
        if (section === 'elements') addElement(accent);
        if (section === 'outputs') addOutput(accent);
        render();
    }

    /** Mesh nodes as their triangles, each copy where it is; see-through in a boolean, which draws without them. */
    /** A selected operand, drawn only as part of its boolean: its edges
     * in front of everything, so the selection shows where it is. */
    function addChosenOperands(accent: THREE.Color) {
        for (const node of details.geometry) {
            if (node.kind !== 'object' || !node.enabled || !chosen(node.id)) continue;
            if (!isOperand(details, node)) continue;
            const shape = solid(node.shape);
            const world = objectWorld3(details, node);
            if (!shape || !world) continue;
            const edges = new THREE.LineSegments(
                new THREE.EdgesGeometry(geometryOf(shape), 25),
                new THREE.LineBasicMaterial({ color: accent, depthTest: false })
            );
            edges.matrixAutoUpdate = false;
            edges.matrix.copy(matrixOf(world));
            edges.renderOrder = 3;
            content.add(edges);
        }
    }

    function addMeshNodes(inGeometry: boolean, accent: THREE.Color, fg: THREE.Color) {
        for (const node of details.geometry.filter(isMesh)) {
            const view = meshView(details, node);
            const scale = meshScale(node);
            if (!view || scale == null || !node.enabled || hidden(node.id)) continue;
            const geometry = new THREE.BufferGeometry();
            geometry.setAttribute(
                'position',
                new THREE.BufferAttribute(new Float32Array(view.vertices), 3)
            );
            geometry.setIndex(view.triangles);
            geometry.computeVertexNormals();
            const material = details.materials.find((m) => m.id === node.material);
            const { r, g, b, a } = material?.rgba ?? { r: 160, g: 160, b: 160, a: 255 };
            const isSelected = inGeometry && chosen(node.id);
            const opacity =
                (seeThrough || isOperand(details, node) || !view.closed ? 0.3 : 1) * (a / 255);
            const scaling = new THREE.Matrix4().makeScale(scale, scale, scale);
            for (const map of nodeMaps(details, node)) {
                const world = matrixOf(map).multiply(scaling);
                const solid = new THREE.Mesh(
                    geometry,
                    new THREE.MeshStandardMaterial({
                        color: new THREE.Color(`rgb(${r}, ${g}, ${b})`),
                        emissive: isSelected ? accent : new THREE.Color(0),
                        emissiveIntensity: isSelected ? 0.8 : 0,
                        transparent: opacity < 1,
                        opacity,
                        depthWrite: opacity >= 1,
                        side: THREE.DoubleSide,
                        roughness: 0.75,
                        metalness: 0.05,
                        polygonOffset: true,
                        polygonOffsetFactor: 1,
                        polygonOffsetUnits: 1
                    })
                );
                const edges = new THREE.LineSegments(
                    new THREE.EdgesGeometry(geometry, 25),
                    new THREE.LineBasicMaterial({
                        color: isSelected ? accent : fg,
                        transparent: !isSelected,
                        opacity: isSelected ? 1 : 0.25
                    })
                );
                for (const drawn of [solid, edges]) {
                    drawn.matrixAutoUpdate = false;
                    drawn.matrix.copy(world);
                    if (isSelected) drawn.renderOrder = 2;
                    content.add(drawn);
                }
                solid.userData.id = node.id;
                solid.userData.kind = node.kind;
                pickable.push(solid);
            }
        }
    }

    /** Boards' dielectric layers: the outline extruded through each, see-through. */
    function addBoards(inGeometry: boolean, accent: THREE.Color) {
        for (const node of details.geometry.filter(isBoard)) {
            const view = boardView(details, node);
            if (!view || !view.outline.length || !node.enabled || hidden(node.id)) continue;
            const left = new Set(node.leave_out?.layers ?? []);
            const toVectors = (loop: number[][]) => loop.map(([x, y]) => new THREE.Vector2(x, y));
            const outline = new THREE.Shape(toVectors(view.outline[0]));
            outline.holes = view.outline.slice(1).map((loop) => new THREE.Path(toVectors(loop)));
            const isSelected = inGeometry && chosen(node.id);
            for (const layer of view.layers) {
                if (layer.copper || left.has(layer.name) || layer.top <= layer.bottom) continue;
                const id = node.dielectrics?.[layer.name];
                const material = details.materials.find((m) => m.id === id);
                const { r, g, b } = material?.rgba ?? { r: 60, g: 140, b: 80 };
                const geometry = new THREE.ExtrudeGeometry(outline, {
                    depth: layer.top - layer.bottom,
                    bevelEnabled: false,
                    curveSegments: 1
                });
                geometry.translate(0, 0, layer.bottom);
                for (const map of nodeMaps(details, node)) {
                    const slab = new THREE.Mesh(
                        geometry,
                        new THREE.MeshStandardMaterial({
                            color: new THREE.Color(`rgb(${r}, ${g}, ${b})`),
                            emissive: isSelected ? accent : new THREE.Color(0),
                            emissiveIntensity: isSelected ? 0.8 : 0,
                            transparent: true,
                            opacity: 0.45,
                            depthWrite: false,
                            side: THREE.DoubleSide
                        })
                    );
                    slab.matrixAutoUpdate = false;
                    slab.matrix.copy(matrixOf(map));
                    slab.userData.id = node.id;
                    slab.userData.kind = node.kind;
                    pickable.push(slab);
                    content.add(slab);
                }
            }
        }
    }

    /** Sheets as flat polygons, wires as lines, each copy where it is. */
    function addConductors(inGeometry: boolean, accent: THREE.Color, fg: THREE.Color) {
        for (const { node, pieces } of shownConductors(details)) {
            if (hidden(node.id)) continue;
            const material = details.materials.find((m) => m.id === conductorMaterial(node));
            const { r, g, b } = material?.rgba ?? { r: 160, g: 160, b: 160 };
            const color = new THREE.Color(`rgb(${r}, ${g}, ${b})`);
            const isSelected = inGeometry && chosen(node.id);
            for (const points of pieces) {
                const vectors = points.map((p) => new THREE.Vector3(...p));
                if (node.kind === 'wire') {
                    const wire = new THREE.Line(
                        new THREE.BufferGeometry().setFromPoints(vectors),
                        new THREE.LineBasicMaterial({ color: isSelected ? accent : color })
                    );
                    if (isSelected) wire.renderOrder = 2;
                    content.add(wire);
                    continue;
                }
                // Triangulated in the sheet's own plane: the two axes it spans.
                const normal = new THREE.Vector3();
                for (let k = 0; k < vectors.length; k++) {
                    const [a, c] = [vectors[k], vectors[(k + 1) % vectors.length]];
                    normal.x += (a.y - c.y) * (a.z + c.z);
                    normal.y += (a.z - c.z) * (a.x + c.x);
                    normal.z += (a.x - c.x) * (a.y + c.y);
                }
                const across = [normal.x, normal.y, normal.z].map(Math.abs);
                const drop = across.indexOf(Math.max(...across));
                const [u, v] = [0, 1, 2].filter((i) => i !== drop);
                const flat = points.map((p) => new THREE.Vector2(p[u], p[v]));
                const geometry = new THREE.BufferGeometry().setFromPoints(vectors);
                if (vectors.length > 2)
                    geometry.setIndex(THREE.ShapeUtils.triangulateShape(flat, []).flat());
                const sheet = new THREE.Mesh(
                    geometry,
                    new THREE.MeshStandardMaterial({
                        color,
                        emissive: isSelected ? accent : new THREE.Color(0),
                        emissiveIntensity: isSelected ? 0.8 : 0,
                        side: THREE.DoubleSide,
                        roughness: 0.6,
                        metalness: 0.2
                    })
                );
                sheet.userData.id = node.id;
                sheet.userData.kind = node.kind;
                pickable.push(sheet);
                content.add(sheet);
                content.add(
                    new THREE.LineLoop(
                        new THREE.BufferGeometry().setFromPoints(vectors),
                        new THREE.LineBasicMaterial({
                            color: isSelected ? accent : fg,
                            transparent: !isSelected,
                            opacity: isSelected ? 1 : 0.35
                        })
                    )
                );
            }
        }
    }

    /**
     * The mesh: its lines on the chosen plane, the extent inside the PML,
     * and along each axis, beside the domain's edge, the slabs of cells
     * too coarse to be fine (amber) or poor (red).
     */
    /** The layer of cells beside the mesh plane on the kept side, filled with
     * their materials' colors as the solver samples them; the background
     * left clear. */
    function addSection(n: number, u: number, v: number) {
        const cells = mesh?.materials;
        if (!mesh || !cells) return;
        const lines = mesh.lines;
        const counts = [0, 1, 2].map((i) => lines[i].length - 1);
        const layerAt = Math.min(
            Math.max(meshSide < 0 ? planeIndex - 1 : planeIndex, 0),
            counts[n] - 1
        );
        const at = lines[n][planeIndex];
        const colors = new Map(
            details.materials.map((m) => [
                m.id,
                new THREE.Color(`rgb(${m.rgba.r}, ${m.rgba.g}, ${m.rgba.b})`)
            ])
        );
        const cell: number[] = [0, 0, 0];
        const idAt = (a: number, b: number) => {
            cell[n] = layerAt;
            cell[u] = a;
            cell[v] = b;
            return cells[cell[0] + counts[0] * (cell[1] + counts[1] * cell[2])];
        };
        const corner = (a: number, b: number) => {
            const p = [0, 0, 0];
            p[n] = at;
            p[u] = a;
            p[v] = b;
            return p;
        };
        const positions: number[] = [];
        const tints: number[] = [];
        for (let b = 0; b < counts[v]; b++) {
            let a = 0;
            while (a < counts[u]) {
                const id = idAt(a, b);
                let end = a + 1;
                while (end < counts[u] && idAt(end, b) === id) end++;
                const color = colors.get(id);
                if (color && id !== details.domain.background) {
                    const [a0, a1, b0, b1] = [
                        lines[u][a],
                        lines[u][end],
                        lines[v][b],
                        lines[v][b + 1]
                    ];
                    for (const [p, q] of [
                        [a0, b0],
                        [a1, b0],
                        [a1, b1],
                        [a0, b0],
                        [a1, b1],
                        [a0, b1]
                    ]) {
                        positions.push(...corner(p, q));
                        tints.push(color.r, color.g, color.b);
                    }
                }
                a = end;
            }
        }
        if (!positions.length) return;
        const section = new THREE.BufferGeometry();
        section.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
        section.setAttribute('color', new THREE.Float32BufferAttribute(tints, 3));
        const filled = new THREE.Mesh(
            section,
            new THREE.MeshBasicMaterial({
                vertexColors: true,
                // Opaque: faces on the plane, cut in specks by float error,
                // must not show through.
                transparent: true,
                opacity: 1,
                // Faces lying on the plane would fight it for depth; with the
                // camera's side cut away nothing kept is in front of it.
                depthTest: false,
                depthWrite: false,
                side: THREE.DoubleSide
            })
        );
        filled.renderOrder = 5;
        meshLayer.add(filled);
    }

    function addMesh(layer: THREE.Group) {
        if (!mesh) return;
        const warn = themeColor('--color-warn');
        const danger = themeColor('--color-danger');
        const lines = mesh.lines;
        const n = axisIndex[meshNormal];
        const [u, v] = [0, 1, 2].filter((i) => i !== n);
        const at = lines[n][planeIndex];
        const low = (i: number) => lines[i][0];
        const high = (i: number) => lines[i][lines[i].length - 1];
        const point = (a: number, b: number): Vec3 => {
            const p: Vec3 = [0, 0, 0];
            p[n] = at;
            p[u] = a;
            p[v] = b;
            return p;
        };
        const positions: number[] = [];
        for (const a of lines[u]) positions.push(...point(a, low(v)), ...point(a, high(v)));
        for (const b of lines[v]) positions.push(...point(low(u), b), ...point(high(u), b));
        const grid = new THREE.BufferGeometry();
        grid.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
        // Over everything, in a color that shows on bodies and background.
        const gridLines = new THREE.LineSegments(
            grid,
            new THREE.LineBasicMaterial({
                color: themeColor('--color-accent'),
                transparent: true,
                opacity: 0.75,
                depthTest: false
            })
        );
        gridLines.renderOrder = 10;
        layer.add(gridLines);
        addSection(n, u, v);
        // The plane's PML, around the extent, tinted as in 2D.
        const inner = mesh.extent;
        const tint = (color: THREE.Color, opacity: number) =>
            new THREE.MeshBasicMaterial({
                color,
                transparent: true,
                opacity,
                depthWrite: false,
                side: THREE.DoubleSide
            });
        const strips: [number, number, number, number][] = [
            [low(u), inner.min[u], low(v), high(v)],
            [inner.max[u], high(u), low(v), high(v)],
            [inner.min[u], inner.max[u], low(v), inner.min[v]],
            [inner.min[u], inner.max[u], inner.max[v], high(v)]
        ];
        for (const [a0, a1, b0, b1] of strips) {
            if (!(a1 > a0 && b1 > b0)) continue;
            const strip: Box3 = { min: [0, 0, 0], max: [0, 0, 0] };
            strip.min[n] = strip.max[n] = at;
            [strip.min[u], strip.max[u], strip.min[v], strip.max[v]] = [a0, a1, b0, b1];
            layer.add(faceQuad(strip, `${AXES[n]}_min` as Face, tint(warn, 0.1)));
        }
        layer.add(boxLines({ min: mesh.extent.min, max: mesh.extent.max }, warn));
        const span = Math.max(...[0, 1, 2].map((i) => inner.max[i] - inner.min[i]));
        const thick = span * 0.012;
        for (const axis of [0, 1, 2]) {
            for (const run of mesh.runs[axis]) {
                if (run.resolution === 'fine') continue;
                const size: Vec3 = [thick, thick, thick];
                // Along the extent's edge, just outside it.
                const center: Vec3 = [0, 1, 2].map((i) => inner.min[i] - thick) as Vec3;
                const [start, end] = [
                    Math.max(run.start, inner.min[axis]),
                    Math.min(run.end, inner.max[axis])
                ];
                if (!(end > start)) continue;
                size[axis] = end - start;
                center[axis] = (start + end) / 2;
                const band = new THREE.Mesh(
                    new THREE.BoxGeometry(...size),
                    new THREE.MeshBasicMaterial({
                        color: run.resolution === 'poor' ? danger : warn
                    })
                );
                band.position.set(...center);
                layer.add(band);
            }
        }
    }

    /** The selected excitation: a plane wave's travel and E, or a port's place. */
    function addExcitation(accent: THREE.Color) {
        const excitation = details.excitations.find((e) => e.id === selected);
        if (!excitation || !extent) return;
        const kind = excitation.kind;
        const outer = extent.outer;
        const center = new THREE.Vector3(
            ...([0, 1, 2].map((i) => (outer.min[i] + outer.max[i]) / 2) as Vec3)
        );
        const span = Math.max(...[0, 1, 2].map((i) => outer.max[i] - outer.min[i]));
        if (kind.type === 'plane_wave') {
            const [theta, phi, psi] = [
                value(kind.direction.theta),
                value(kind.direction.phi),
                value(kind.polarization.angle)
            ];
            if (theta == null || phi == null || psi == null) return;
            const rad = Math.PI / 180;
            const [st, ct, sp, cp, ss, cs] = [
                Math.sin(theta * rad),
                Math.cos(theta * rad),
                Math.sin(phi * rad),
                Math.cos(phi * rad),
                Math.sin(psi * rad),
                Math.cos(psi * rad)
            ];
            const k = new THREE.Vector3(st * cp, st * sp, ct);
            const e = new THREE.Vector3(cs * ct * cp - ss * sp, cs * ct * sp + ss * cp, -cs * st);
            const length = span * 0.45;
            const tail = center.clone().addScaledVector(k, -span * 0.9);
            content.add(new THREE.ArrowHelper(k, tail, length, accent, length * 0.2, length * 0.1));
            content.add(
                new THREE.ArrowHelper(e, tail, length * 0.5, 0xd9534f, length * 0.12, length * 0.06)
            );
        } else if (kind.type === 'waveguide_port') {
            // A rectangle takes its part of the face; the face's own axis
            // keeps the domain's.
            const rectangle = kind.region && 'min' in kind.region ? kind.region : null;
            const pick = (corner: 'min' | 'max', i: number) =>
                (rectangle && value(rectangle[corner][(['x', 'y', 'z'] as const)[i]])) ??
                outer[corner][i];
            const area: Box3 = {
                min: [0, 1, 2].map((i) => pick('min', i)) as Vec3,
                max: [0, 1, 2].map((i) => pick('max', i)) as Vec3
            };
            content.add(
                faceQuad(
                    area,
                    kind.face,
                    new THREE.MeshBasicMaterial({
                        color: accent,
                        transparent: true,
                        opacity: 0.3,
                        depthWrite: false,
                        side: THREE.DoubleSide
                    })
                )
            );
            // Each mode's voltage path and current loop, on the face.
            const bounds = [0, 1, 2].map((i) => [outer.min[i], outer.max[i]] as [number, number]);
            for (const line of portLines(kind, bounds)) {
                if (line.path)
                    addVoltage(voltagePath(line.path[0], line.path[1], snapLines()), accent, span);
                if (line.loop) {
                    const { corners } = currentLoop(
                        line.loop[0],
                        line.loop[1],
                        line.normal,
                        snapLines()
                    );
                    // Counterclockwise seen from inside the domain: into it.
                    addLoop(line.side === 1 ? corners : corners.reverse(), accent, span);
                }
            }
        } else if (
            kind.type === 'discrete_port' ||
            kind.type === 'voltage_source' ||
            kind.type === 'current_source'
        ) {
            addPath(kind.position, kind.end, accent, span);
        }
    }

    /** The selected element's path. */
    function addElement(accent: THREE.Color) {
        const element = details.elements.find((e) => e.id === selected);
        if (!element || !extent) return;
        const outer = extent.outer;
        const span = Math.max(...[0, 1, 2].map((i) => outer.max[i] - outer.min[i]));
        addPath(element.position, element.end, accent, span);
    }

    /**
     * A path of edges as the solver meshes it: from the point along x, then
     * y, then z to the end, with its device at the middle of its length.
     */
    function addPath(
        position: Parameters<typeof pointOf>[0],
        end: Parameters<typeof pointOf>[0] | null | undefined,
        accent: THREE.Color,
        span: number
    ) {
        const start = pointOf(position);
        if (!start) return;
        const last = end ? pointOf(end) : null;
        const points = [start];
        if (last) {
            points.push(new THREE.Vector3(last.x, start.y, start.z));
            points.push(new THREE.Vector3(last.x, last.y, start.z));
            points.push(last);
        }
        content.add(
            new THREE.Line(
                new THREE.BufferGeometry().setFromPoints(points),
                new THREE.LineBasicMaterial({ color: accent, depthTest: false })
            )
        );
        // The device: halfway along the path.
        const lengths = points.slice(1).map((point, k) => point.distanceTo(points[k]));
        let rest = lengths.reduce((a, b) => a + b, 0) / 2;
        let middle = start.clone();
        for (let k = 0; k < lengths.length; k++) {
            if (rest <= lengths[k] && lengths[k] > 0) {
                middle = points[k].clone().lerp(points[k + 1], rest / lengths[k]);
                break;
            }
            rest -= lengths[k];
        }
        content.add(marker(middle, accent, span));
    }

    function marker(at: THREE.Vector3, color: THREE.Color, span: number): THREE.Mesh {
        const dot = new THREE.Mesh(
            new THREE.SphereGeometry(span * 0.01, 16, 8),
            new THREE.MeshBasicMaterial({ color, depthTest: false })
        );
        dot.position.copy(at);
        dot.renderOrder = 3;
        return dot;
    }

    /** A cone at `to`, pointing from `from`, for a line's direction. */
    function arrowHead(
        from: THREE.Vector3,
        to: THREE.Vector3,
        color: THREE.Color,
        span: number
    ): THREE.Mesh {
        const cone = new THREE.Mesh(
            new THREE.ConeGeometry(span * 0.012, span * 0.035, 16),
            new THREE.MeshBasicMaterial({ color, depthTest: false })
        );
        const direction = to.clone().sub(from).normalize();
        cone.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), direction);
        // The cone's tip at `to`.
        cone.position.copy(to).addScaledVector(direction, -span * 0.0175);
        cone.renderOrder = 3;
        return cone;
    }

    /** A line through `points` in front of everything, closed if asked. */
    function overlayLine(points: THREE.Vector3[], color: THREE.Color, closed: boolean) {
        const shape = closed ? THREE.LineLoop : THREE.Line;
        const line = new shape(
            new THREE.BufferGeometry().setFromPoints(points),
            new THREE.LineBasicMaterial({ color, depthTest: false })
        );
        line.renderOrder = 3;
        return line;
    }

    /** The shown mesh's lines and extent, where paths and loops snap to. */
    function snapLines(): MeshLines | null {
        if (!mesh) return null;
        const { min, max } = mesh.extent;
        return {
            lines: mesh.lines,
            extent: [
                [min[0], max[0]],
                [min[1], max[1]],
                [min[2], max[2]]
            ]
        };
    }

    /** A point's three coordinates, those not given at the domain's middle. */
    function coordinates(p: PointExprInfo, outer: Box3): Vec3 {
        return (['x', 'y', 'z'] as const).map(
            (axis, i) => value(p[axis]) ?? (outer.min[i] + outer.max[i]) / 2
        ) as Vec3;
    }

    /** The selected output: a probe's point, a monitor's region, a voltage's path with its
     * direction or a current's loop with the way it runs, on the mesh where it is shown. */
    function addOutput(accent: THREE.Color) {
        const output = details.outputs.find((o) => o.id === selected);
        if (!output || !extent) return;
        const kind = output.kind;
        const outer = extent.outer;
        const span = Math.max(...[0, 1, 2].map((i) => outer.max[i] - outer.min[i]));
        if (kind.type === 'field_probe') {
            const at = pointOf(kind.position);
            if (at) content.add(marker(at, accent, span));
        } else if (kind.type === 'field_monitor') {
            const region: Box3 = kind.region
                ? {
                      min: [0, 1, 2].map(
                          (i) =>
                              value(kind.region!.min[(['x', 'y', 'z'] as const)[i]]) ?? outer.min[i]
                      ) as Vec3,
                      max: [0, 1, 2].map(
                          (i) =>
                              value(kind.region!.max[(['x', 'y', 'z'] as const)[i]]) ?? outer.max[i]
                      ) as Vec3
                  }
                : outer;
            content.add(boxLines(region, accent));
        } else if (kind.type === 'voltage') {
            const corners = voltagePath(
                coordinates(kind.position, outer),
                coordinates(kind.end, outer),
                snapLines()
            );
            addVoltage(corners, accent, span);
        } else if (kind.type === 'current') {
            const { corners } = currentLoop(
                coordinates(kind.region.min, outer),
                coordinates(kind.region.max, outer),
                null,
                snapLines()
            );
            addLoop(corners, accent, span);
        }
    }

    /** A voltage path: a dot at its first end, an arrow at its second. */
    function addVoltage(path: Vec3[], accent: THREE.Color, span: number) {
        const corners = path.map((point) => new THREE.Vector3(...point));
        content.add(overlayLine(corners, accent, false));
        content.add(marker(corners[0], accent, span));
        if (corners.length > 1)
            content.add(
                arrowHead(corners[corners.length - 2], corners[corners.length - 1], accent, span)
            );
    }

    /** A current loop, with an arrow the way it runs. */
    function addLoop(loop: Vec3[], accent: THREE.Color, span: number) {
        const points = loop.map((point) => new THREE.Vector3(...point));
        content.add(overlayLine(points, accent, true));
        const middle = points[0].clone().lerp(points[1], 0.5);
        content.add(arrowHead(points[0], middle, accent, span));
    }

    // ---- The camera.

    function fit() {
        if (!camera || !controls) return;
        const box = extent?.outer ?? { min: [0, 0, 0], max: [10, 10, 10] };
        const center = new THREE.Vector3(
            ...([0, 1, 2].map((i) => (box.min[i] + box.max[i]) / 2) as Vec3)
        );
        const radius = 0.5 * Math.hypot(...[0, 1, 2].map((i) => box.max[i] - box.min[i])) || 10;
        const aspect = width > 0 && height > 0 ? width / height : 1;
        const fov = (FOV * Math.PI) / 180;
        const fitting = Math.min(fov, 2 * Math.atan(TAN_HALF * aspect));
        const distance = (radius / Math.sin(fitting / 2)) * 1.05;
        const direction = new THREE.Vector3(1, -1.6, 0.9).normalize();
        camera.position.copy(center).addScaledVector(direction, distance);
        place(distance, radius * 1.05 * Math.max(1, 1 / aspect));
        controls.target.copy(center);
        controls.update();
        views.delete(store.id);
        placed = false;
        render();
    }

    /** Sets both cameras' depth range for `distance` from the target, and
     * the orthographic one's `half` height. */
    function place(distance: number, half: number) {
        if (!perspective || !parallel || !camera) return;
        perspective.near = distance / 1000;
        perspective.far = distance * 100;
        parallel.near = -distance * 100;
        parallel.far = distance * 100;
        const aspect = width > 0 && height > 0 ? width / height : 1;
        parallel.top = half;
        parallel.bottom = -half;
        parallel.left = -half * aspect;
        parallel.right = half * aspect;
        parallel.zoom = 1;
        perspective.updateProjectionMatrix();
        parallel.updateProjectionMatrix();
    }

    /** Half the height the view shows at the target. */
    function shownHalf(): number {
        if (!camera || !controls) return 1;
        if (camera instanceof THREE.OrthographicCamera) return camera.top / camera.zoom;
        return camera.position.distanceTo(controls.target) * TAN_HALF;
    }

    /** Switches between perspective and orthographic projection, keeping
     * what the view shows at the target. */
    function project(ortho: boolean) {
        if (!perspective || !parallel || !camera || !controls) return;
        const half = shownHalf();
        const direction = camera.position.clone().sub(controls.target).normalize();
        const next = ortho ? parallel : perspective;
        const distance = half / TAN_HALF;
        next.position.copy(controls.target).addScaledVector(direction, distance);
        camera = next;
        place(distance, half);
        controls.object = next;
        controls.update();
        orthographic = ortho;
        placed = true;
        remember();
        render();
    }

    let turning = 0;
    /** Turns the view to look along `-direction` at the target, keeping its
     * distance and size. */
    function look(direction: THREE.Vector3) {
        if (!camera || !controls) return;
        const target = controls.target.clone();
        const distance = camera.position.distanceTo(target);
        const from = camera.position.clone().sub(target).normalize();
        // Straight down or up, the front stays below.
        const to = direction.clone().normalize();
        if (Math.abs(to.z) > 0.9999) to.set(0, -1e-4, Math.sign(to.z)).normalize();
        const start = performance.now();
        const id = ++turning;
        const frame = (now: number) => {
            if (id !== turning || !camera || !controls) return;
            const t = Math.min(1, (now - start) / 250);
            const ease = t * (2 - t);
            const along = from.clone().lerp(to, ease);
            if (along.lengthSq() < 1e-8) along.copy(to);
            camera.position.copy(target).addScaledVector(along.normalize(), distance);
            controls.update();
            if (t < 1) requestAnimationFrame(frame);
        };
        placed = true;
        requestAnimationFrame(frame);
    }

    /** Turns the view about the selected node or group, keeping how far
     * and from where it is seen. */
    function focus() {
        if (!camera || !controls || section !== 'geometry' || selectedNode == null) return;
        const box = new THREE.Box3();
        content.traverse((object) => {
            const id = object.userData.id;
            if (typeof id === 'number' && chosen(id)) box.expandByObject(object);
        });
        // An operand is drawn only as part of its boolean: its own box, then.
        const own = box.isEmpty() ? nodeBox(details, selectedNode) : null;
        if (own) box.set(new THREE.Vector3(...own.min), new THREE.Vector3(...own.max));
        if (box.isEmpty()) return;
        const center = box.getCenter(new THREE.Vector3());
        camera.position.add(center.clone().sub(controls.target));
        controls.target.copy(center);
        controls.update();
        placed = true;
        remember();
        render();
    }

    function keydown(event: KeyboardEvent) {
        if (event.key === 'Escape' && choices) {
            event.preventDefault();
            choices = null;
            return;
        }
        const editing = (event.target as HTMLElement | null)?.closest(
            'input, textarea, select, [contenteditable]'
        );
        if (
            event.key.toLowerCase() === 'f' &&
            !editing &&
            !event.ctrlKey &&
            !event.altKey &&
            !event.metaKey &&
            !event.defaultPrevented
        ) {
            event.preventDefault();
            focus();
        }
    }

    function remember() {
        if (!camera || !controls || !placed) return;
        views.set(store.id, {
            position: camera.position.toArray(),
            target: controls.target.toArray(),
            orthographic,
            half: shownHalf()
        });
    }

    onMount(() => {
        renderer = new THREE.WebGLRenderer({ antialias: true });
        renderer.setPixelRatio(window.devicePixelRatio);
        host.appendChild(renderer.domElement);
        perspective = new THREE.PerspectiveCamera(FOV, 1, 0.01, 1e6);
        perspective.up.set(0, 0, 1);
        parallel = new THREE.OrthographicCamera(-1, 1, 1, -1, -1e6, 1e6);
        parallel.up.set(0, 0, 1);
        camera = untrack(() => orthographic) ? parallel : perspective;
        controls = new OrbitControls(camera, renderer.domElement);
        controls.zoomToCursor = true;
        controls.addEventListener('start', () => (placed = true));
        controls.addEventListener('change', () => {
            remember();
            render();
        });
        const saved = untrack(() => views.get(store.id));
        resize();
        if (saved) {
            camera.position.fromArray(saved.position);
            controls.target.fromArray(saved.target);
            const distance = camera.position.distanceTo(controls.target);
            place(distance, saved.half ?? distance * TAN_HALF);
            controls.update();
        } else fit();
        build();
        return () => {
            controls?.dispose();
            dispose(content);
            renderer?.dispose();
            renderer?.domElement.remove();
            renderer = null;
        };
    });

    function resize() {
        if (!renderer || !camera || width <= 0 || height <= 0) return;
        renderer.setSize(width, height);
        if (perspective) {
            perspective.aspect = width / height;
            perspective.updateProjectionMatrix();
        }
        if (parallel) {
            parallel.left = parallel.bottom * (width / height);
            parallel.right = parallel.top * (width / height);
            parallel.updateProjectionMatrix();
        }
        if (placed) render();
        else fit();
    }

    $effect(() => {
        void [width, height];
        untrack(resize);
    });

    $effect(() => {
        // Rebuilds on any change to what is drawn.
        void [
            bodies,
            ghosts,
            extent,
            selectedNode,
            section,
            seeThrough,
            hiddenNodes,
            showAxes,
            details.materials,
            details.domain,
            details.geometry
        ];
        void [details.excitations, details.outputs, details.elements];
        void details.geometry.filter(isBoard).map((node) => boardView(details, node));
        void details.geometry.filter(isMesh).map((node) => meshView(details, node));
        void details.geometry.map((node) => node.kind === 'boolean' && bevelView(details, node));
        untrack(build);
    });

    $effect(() => {
        void [mesh, meshNormal, planeIndex];
        untrack(() => {
            buildMesh();
            render();
        });
    });

    $effect(() => loadBoards(details));
    $effect(() => loadMeshes(details));
    $effect(() => {
        void [details.geometry, details.parameters];
        untrack(() => loadBevels(details));
    });

    // ---- Picking: a click, not a drag, selects the object under it; a
    // press held still lists everything under it, to choose from.

    let down: { x: number; y: number } | null = null;
    let holdTimer: ReturnType<typeof setTimeout> | null = null;
    /** What the last click hit first, for clicks again to climb from. */
    let lastHit: number | null = null;
    /** The pick list a held press opened, where it was. */
    let choices = $state<{
        x: number;
        y: number;
        nodes: { id: number; boolean: boolean; parent?: boolean }[];
    } | null>(null);

    /** Every geometry node under a point, nearest first, each once. */
    function nodesAt(clientX: number, clientY: number) {
        if (!camera) return [];
        const bounds = host.getBoundingClientRect();
        const pointer = new THREE.Vector2(
            ((clientX - bounds.left) / bounds.width) * 2 - 1,
            -((clientY - bounds.top) / bounds.height) * 2 + 1
        );
        const ray = new THREE.Raycaster();
        ray.setFromCamera(pointer, camera);
        // Things meeting at the same spot, such as a sheet on a substrate's
        // face, are hit at the same distance: the smaller one, which lies on
        // the other, comes first.
        const size = new Map<THREE.Object3D, number>();
        const sizeOf = (object: THREE.Object3D) => {
            let value = size.get(object);
            if (value == null) {
                value = new THREE.Box3()
                    .setFromObject(object)
                    .getSize(new THREE.Vector3())
                    .length();
                size.set(object, value);
            }
            return value;
        };
        const hits = ray.intersectObjects(pickable, false);
        hits.sort((a, b) => {
            const tie = 1e-5 * Math.max(a.distance, b.distance);
            if (Math.abs(a.distance - b.distance) > tie) return a.distance - b.distance;
            return sizeOf(a.object) - sizeOf(b.object);
        });
        const nodes: { id: number; boolean: boolean }[] = [];
        for (const hit of hits) {
            const id = hit.object.userData.id as number;
            if (!nodes.some((node) => node.id === id))
                nodes.push({ id, boolean: hit.object.userData.kind === 'boolean' });
        }
        return nodes;
    }

    /** Each node followed by the groups that hold it, innermost first, each
     * once, to be selected as groups. */
    function withParents(nodes: { id: number; boolean: boolean }[]) {
        const listed: { id: number; boolean: boolean; parent?: boolean }[] = [];
        for (const node of nodes) {
            if (!listed.some((entry) => entry.id === node.id)) listed.push(node);
            const parent = details.geometry.find((entry) => entry.id === node.id)?.parent;
            for (const holder of ancestors(details, parent)) {
                if (!listed.some((entry) => entry.id === holder.id))
                    listed.push({ id: holder.id, boolean: true, parent: true });
            }
        }
        return listed;
    }

    function choose(node: { id: number; boolean: boolean } | undefined) {
        if (node?.boolean) selectGroup(store.id, node.id);
        else select(store.id, 'geometry', node?.id ?? null);
    }

    function press(event: PointerEvent) {
        choices = null;
        if (event.button !== 0) return;
        down = { x: event.clientX, y: event.clientY };
        if (holdTimer) clearTimeout(holdTimer);
        if (section !== 'geometry') return;
        const at = { x: event.clientX, y: event.clientY };
        holdTimer = setTimeout(() => {
            holdTimer = null;
            if (!down) return;
            const nodes = withParents(nodesAt(at.x, at.y));
            if (nodes.length < 2) return;
            const bounds = host.getBoundingClientRect();
            down = null;
            choices = { x: at.x - bounds.left, y: at.y - bounds.top, nodes };
        }, 450);
    }

    function moveDuringPress(event: PointerEvent) {
        if (down && Math.hypot(event.clientX - down.x, event.clientY - down.y) > 4 && holdTimer) {
            clearTimeout(holdTimer);
            holdTimer = null;
        }
    }

    function pick(event: PointerEvent) {
        if (holdTimer) {
            clearTimeout(holdTimer);
            holdTimer = null;
        }
        if (!down || !camera || section !== 'geometry') return;
        const moved = Math.hypot(event.clientX - down.x, event.clientY - down.y);
        down = null;
        if (moved > 4) return;
        const through = ui.clickThrough(store.id);
        const hit = nodesAt(event.clientX, event.clientY).find(
            (node) => !through.some((held) => isWithin(details, node.id, held))
        );
        // Clicked again, the same thing gives way to what holds it, in turn,
        // and after the outermost to itself.
        const chain = hit ? withParents([hit]) : [];
        const at = hit?.id === lastHit ? chain.findIndex((node) => node.id === selectedNode) : -1;
        lastHit = hit?.id ?? null;
        choose(chain[(at + 1) % Math.max(chain.length, 1)]);
    }
</script>

<div
    class="bg-inset relative min-h-0 flex-1 overflow-hidden select-none"
    bind:clientWidth={width}
    bind:clientHeight={height}>
    <div
        bind:this={host}
        class="absolute inset-0"
        role="presentation"
        onpointerdown={press}
        onpointermove={moveDuringPress}
        onpointerup={pick}>
    </div>

    {#if choices}
        {@const at = choices}
        <div
            class="bg-panel border-line absolute z-20 grid min-w-40 rounded-md border py-1 text-xs shadow-lg"
            style:left="{at.x + 6}px"
            style:top="{at.y + 6}px"
            role="menu"
            aria-label="Pick what lies under the pointer">
            <span class="text-muted px-2.5 py-1">
                Under the pointer, nearest first, with what holds them
            </span>
            {#each at.nodes as node (node.id)}
                {@const info = details.geometry.find((entry) => entry.id === node.id)}
                <button
                    type="button"
                    role="menuitem"
                    class="hover:bg-hover flex items-center gap-2 px-2.5 py-1 text-left"
                    onclick={() => {
                        choose(node);
                        choices = null;
                    }}>
                    <span class={['truncate', node.parent && 'text-muted pl-2']}>
                        {node.parent ? 'in ' : ''}{info?.name ?? `node ${node.id}`}
                    </span>
                    <span class="text-muted ml-auto">
                        {info ? kindLabel(info.kind, details.domain.dimension).toLowerCase() : ''}
                    </span>
                </button>
            {/each}
        </div>
    {/if}

    {#if !extent}
        <p class="text-muted pointer-events-none absolute inset-x-0 top-1/2 text-center text-xs">
            {details.geometry.length
                ? 'A solid has a field without a value yet.'
                : 'No solids yet: add one to see the domain.'}
        </p>
    {/if}

    <div
        class="text-faint pointer-events-none absolute bottom-2 left-2 flex flex-col gap-0.5 text-[10px]">
        {#if walls.length}
            <span class="flex gap-2">
                {#each walls as wall (wall)}
                    <span class="flex items-center gap-1">
                        <span
                            class="inline-block size-2 rounded-sm"
                            style="background: #{wallColors[wall]?.toString(16).padStart(6, '0')}">
                        </span>
                        {wall}
                    </span>
                {/each}
            </span>
        {/if}
        <span>{unit} · drag turns, right-drag pans, wheel zooms, F turns about the selection</span>
    </div>

    <div class="absolute top-1.5 right-1.5 flex flex-col gap-1">
        <button
            type="button"
            class="btn btn-ghost btn-sm bg-panel/80 size-7 px-0"
            title="Fit the domain in the view"
            aria-label="Fit the view"
            onclick={fit}>
            <Icon icon={scan} class="size-3.5" />
        </button>
        <button
            type="button"
            class="btn btn-ghost btn-sm bg-panel/80 size-7 px-0"
            title="Turn the view about the selection (F)"
            aria-label="Focus on the selection"
            disabled={section !== 'geometry' || selectedNode == null}
            onclick={focus}>
            <Icon icon={locate} class="size-3.5" />
        </button>
        <button
            type="button"
            class={['btn btn-ghost btn-sm bg-panel/80 size-7 px-0', orthographic && 'text-accent']}
            title="Orthographic projection: {orthographic ? 'on' : 'off, perspective'}"
            aria-label="Orthographic projection"
            aria-pressed={orthographic}
            onclick={() => project(!orthographic)}>
            <Icon icon={boxIcon} class="size-3.5" />
        </button>
        <button
            type="button"
            class={['btn btn-ghost btn-sm bg-panel/80 size-7 px-0', showAxes && 'text-accent']}
            title="Axes at the domain's corner: {showAxes ? 'shown' : 'hidden'}"
            aria-label="Axes"
            aria-pressed={showAxes}
            onclick={() => (showAxes = !showAxes)}>
            <Icon icon={axisIcon} class="size-3.5" />
        </button>
        <button
            type="button"
            class={['btn btn-ghost btn-sm bg-panel/80 size-7 px-0', seeThrough && 'text-accent']}
            title="See through solids: {seeThrough ? 'on' : 'off'}"
            aria-label="See through solids"
            aria-pressed={seeThrough}
            onclick={() => (seeThrough = !seeThrough)}>
            <Icon icon={eye} class="size-3.5" />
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
                      : 'Show the mesh a setup’s mesher makes of the model, on a plane: amber marks coarse cells along the edges, red poor ones'}
                aria-label="Mesh"
                aria-pressed={meshes.setting.show}
                disabled={!details.setups.length}
                onclick={meshes.toggle}>
                <Icon icon={gridLinesIcon} class="size-3.5" />
            </button>
        {/if}
    </div>

    <ViewCube {turn} {orthographic} onlook={(direction) => look(new THREE.Vector3(...direction))} />

    {#if meshes.setting.show && meshes.setupId != null}
        <MeshPicker
            {store}
            loader={meshes}
            summary={mesh
                ? `${mesh.cells.join(' × ')} cells, ${short(mesh.sizes[0])}–${short(mesh.sizes[1])} ${unit} · fewest ${short(mesh.fewest)} per wavelength`
                : null} />
        {#if mesh}
            <div
                class="text-muted bg-panel/80 absolute top-6 left-1/2 flex -translate-x-1/2 items-center gap-2 rounded-md px-2 py-0.5 text-[11px]"
                role="group"
                aria-label="Mesh plane">
                {#each AXES as axis (axis)}
                    <button
                        type="button"
                        class={[
                            'rounded px-1.5',
                            meshNormal === axis ? 'bg-accent-soft text-accent' : 'hover:bg-hover'
                        ]}
                        aria-pressed={meshNormal === axis}
                        onclick={() => {
                            meshNormal = axis;
                            meshIndex = null;
                        }}>
                        {planeNames[axis]}
                    </button>
                {/each}
                <input
                    type="range"
                    class="w-40"
                    min="0"
                    max={Math.max(meshLines.length - 1, 0)}
                    value={planeIndex}
                    aria-label="Mesh plane position"
                    oninput={(event) => (meshIndex = event.currentTarget.valueAsNumber)} />
                <span class="whitespace-nowrap tabular-nums" style:min-width="{planeLabelWidth}ch">
                    {planeLabel(planeIndex)}
                </span>
            </div>
        {/if}
    {/if}
</div>

<svelte:window onkeydown={keydown} />
