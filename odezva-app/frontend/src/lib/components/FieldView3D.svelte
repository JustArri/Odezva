<script lang="ts" module>
    import type { Axis3 } from '$lib/fieldSlice';
    import type { ArrowLength } from '$lib/state/ui.svelte';

    export type FieldPlane = {
        normal: Axis3;
        /** The plane's grid index along its normal. */
        index: number;
        /** `[across, up]` values on it, as `planeAxes` orders them; null while they load. */
        values: ArrayLike<number> | null;
        /** Each node's material id, as `values`; null if the solver gave none. */
        regions: ArrayLike<number> | null;
        /** The real field's components at each node, as `values`, for arrows. */
        vectors?: Partial<Record<Axis3, ArrayLike<number>>> | null;
    };

    /** Values on conductors' triangles: per cell, with its normal, in display units. */
    export type FieldSurface = {
        /** 3 coordinates per vertex. */
        vertices: ArrayLike<number>;
        /** 3 vertex indices per cell. */
        cells: ArrayLike<number>;
        /** 3 components per cell, unit, out of the conductor. */
        normals: ArrayLike<number>;
        /** Each cell's material id. */
        materials: ArrayLike<number>;
        /** One per cell; null while they load. */
        values: ArrayLike<number> | null;
        /** The real field's components per cell, for arrows and vector colors. */
        vectors?: Partial<Record<Axis3, ArrayLike<number>>> | null;
    };

    /** Arrows: about `density` along the longer side of the volume or of each plane, as long
     * as their spacing at `top` (or the 99th percentile shown), shorter as `length` says. */
    export type ArrowOptions = {
        density: number;
        length: ArrowLength;
        top: number | null;
        /** What their colors show, for the color scale when no plane is shown. */
        name: string;
        unit: string;
        /** Through the volume, colored by strength: the field at a node (x outer, z inner),
         * and the nodes' materials. Without it, dark arrows on the planes' `vectors`. */
        volume?: {
            at: (node: number) => [number, number, number];
            regions: ArrayLike<number> | null;
        } | null;
        /** On a dB scale, its floor (negative): weaker arrows are left out, and lengths and
         * colors follow the level over the range above it. Null on a linear scale. */
        db?: number | null;
    };
</script>

<script lang="ts">
    import ViewPanel from './ViewPanel.svelte';
    import { onMount, untrack, type Snippet } from 'svelte';
    import { fitToPane } from '$lib/fitPane';
    import * as THREE from 'three';
    import { labeledAxes } from '$lib/axes3d';
    import { ViewCamera, type SavedView } from '$lib/viewCamera';
    import { VolumeFog } from '$lib/volumeFog';
    import ViewCube from './ViewCube.svelte';
    import LimitHandles from './LimitHandles.svelte';
    import boxIcon from '@iconify-icons/lucide/box';
    import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
    import { FieldGeometry, Lane, type FieldValue, type IsoSurface } from '$lib/fieldGeometry';
    import { isolineLevels, isolines } from '$lib/isolines';
    import Icon from '@iconify/svelte';
    import scan from '@iconify-icons/lucide/scan';
    import axisIcon from '@iconify-icons/lucide/axis-3d';
    import { setViewSwitch, viewSwitches } from '$lib/state/sharedView.svelte';
    import { isWithin } from '$lib/tree';
    import type { ExprInfo, PointExprInfo, ProjectDetails } from '$lib/generated/editor/models';
    import { colormapColor, colormapGradient } from '$lib/colormaps';
    import { mapRange, nearest, rasterize, valueAt } from '$lib/fieldMap';
    import { planeAxes, sectionMaterials, type PlaneSpan } from '$lib/fieldSlice';
    import { geometryOf, matrixOf, sheetGeometry, treeGeometry } from '$lib/solidMeshes';
    import { conductorMaterial, shownConductors } from '$lib/conductors';
    import type { Vec3 } from '$lib/solids';
    import { arrowCells, centroids, cornerCells, cornerValues } from '$lib/surfaceView';
    import { vectorColor } from '$lib/vectorColormaps';
    import { placedBodies, unionSolids } from '$lib/solids';
    import { boardView } from '$lib/boards.svelte';
    import { withPlacedLoads } from '$lib/anchors';
    import { constant } from '$lib/geometry';
    import {
        devicePlace,
        keepVisible,
        leadLines,
        loadsOf,
        loadSymbol,
        symbolColor,
        terminal
    } from '$lib/loadSymbols';
    import { apply3, extent3d } from '$lib/solids';
    import { excitationMarks } from '$lib/excitationMarks';
    import { GLYPH_COLORS } from '$lib/schematic';
    import { isBoard } from '$lib/boards';
    import { outline as shapeOutline } from '$lib/shapes';
    import { ui } from '$lib/state/ui.svelte';

    import { formatValue } from '$lib/units';
    import MathName from './MathName.svelte';
    import VectorLegend from './VectorLegend.svelte';
    import type { VectorColormapId } from '$lib/vectorColormaps';

    let {
        overlay,
        panel,
        mode,
        camera: savedCamera = null,
        oncamera,
        iso = null,
        fog = null,
        isolines: isolineCount = null,
        streams = null,
        grid,
        planes,
        surface = null,
        diverging,
        range: fixed = null,
        limits = null,
        details,
        driven = null,
        blank = null,
        lengthUnit,
        valueName,
        valueUnit,
        arrows = null,
        vectorColors = null,
        height = 480
    }: {
        /** The volume's node coordinates along x, y and z, in display units. */
        grid: Record<Axis3, ArrayLike<number>>;
        planes: FieldPlane[];
        /** A surface's values, drawn on its triangles. */
        surface?: FieldSurface | null;
        diverging: boolean;
        /** The color scale's range; from the planes' values when absent. */
        range?: [number, number] | null;
        /** Handles on the color bar that move its ends, with which ends are fixed. */
        limits?: {
            fixed: { top: boolean; bottom: boolean };
            bottom: boolean;
            onlimit: (
                edge: 'top' | 'bottom',
                value: number | null,
                shown: [number, number]
            ) => void;
            /** An end of the arrows' scale moved: the top in the field's unit, the bottom
             * as the dB floor; null resets it. */
            onarrows?: (edge: 'top' | 'bottom', value: number | null) => void;
            /** Which ends of the arrows' scale are fixed. */
            arrowsFixed?: { top: boolean; bottom: boolean };
        } | null;
        /** The project, whose objects are drawn with the field, in its length unit. */
        details: ProjectDetails;
        /** The excitations the job drove; all of them when `null`. */
        driven?: number[] | null;
        /** Materials that hold no field, left clear on the planes. */
        blank?: ReadonlySet<number> | null;
        lengthUnit: string;
        valueName: string;
        valueUnit: string;
        /** Arrows of the planes' `vectors`, or none. */
        arrows?: ArrowOptions | null;
        /** Planes colored by the whole vector, their `vectors`, whose length is `values`. */
        vectorColors?: VectorColormapId | null;
        /** The view's height until it is fitted to the pane that scrolls it. */
        height?: number;
        /** Controls over the view's bottom edge, such as a player. */
        overlay?: Snippet;
        /** Controls over the view's right side, which a button shows or hides. */
        panel?: Snippet;
        /** What the view is, such as a cut or a 3D view, a switch at its top middle. */
        mode?: Snippet;
        /** Where the camera opens, as `oncamera` last gave it; fitted to the volume when null. */
        camera?: SavedView | null;
        /** Called as the camera moves, with where it is. */
        oncamera?: (camera: SavedView) => void;
        /** Isosurfaces of `values` over the whole volume, at `level` of the color range;
         * a signed range has one at each sign. */
        /** How many isolines each plane draws, inside the color scale; none when null. */
        isolines?: number | null;
        /** Field lines of `fields`, the x, y and z parts at each node, at `phase` when
         * complex, at most `count`. With `key`, what they are of (the run, the quantity),
         * so a period played again reuses them, and `phases`, the period's, made ahead. */
        streams?: {
            fields: ({ data: ArrayLike<number>; complex: boolean } | null)[];
            phase: number;
            phases?: ArrayLike<number>;
            skip?: (node: number) => boolean;
            count: number;
            key?: string;
        } | null;
        iso?: {
            level: number;
            values: () => ArrayLike<number>;
            skip?: (node: number) => boolean;
            key?: string;
            /** A snapshot's field, which the worker reads the values from itself, at `phase`
             * of `value`; its other `phases` are made ahead, keyed by `key` and the phase. */
            field?: {
                fields: ({ data: ArrayLike<number>; complex: boolean } | null)[];
                value: FieldValue;
                phases?: ArrayLike<number>;
                key: string;
            };
        } | null;
        /** The value as fog through the whole volume, `density` thick; with `key`, what it
         * shows, so the same values are not sent again. */
        fog?: {
            density: number;
            /** The share of the color range the fog starts from: clear below it. */
            from: number;
            values: () => ArrayLike<number>;
            skip?: (node: number) => boolean;
            key?: string;
        } | null;
    } = $props();

    // The view fills the pane that scrolls it, with its readout and what follows it, such
    // as a player, still in sight.
    let root = $state<HTMLDivElement>();
    let fitHeight = $state<number | null>(null);
    const viewHeight = $derived(Math.max(360, Math.min(1400, fitHeight ?? height)));
    $effect(() => {
        const element = root;
        if (!element) return;
        return fitToPane(
            element,
            () => untrack(() => viewHeight),
            (height) => (fitHeight = height)
        );
    });

    const AXES: Axis3[] = ['x', 'y', 'z'];
    /** The most texels along a plane's longer side. */
    const MAX_TEXELS = 512;

    let host: HTMLDivElement;
    let width = $state(600);

    let dark = $state(false);
    $effect(() => {
        const root = document.documentElement;
        dark = root.classList.contains('dark');
        const observer = new MutationObserver(() => (dark = root.classList.contains('dark')));
        observer.observe(root, { attributes: true, attributeFilter: ['class'] });
        return () => observer.disconnect();
    });

    /** The top of the arrows' colors, while they color by strength. */
    let arrowTop = $state<number | null>(null);
    // With no plane shown, the color scale is the arrows'.
    const arrowScale = $derived(
        !!arrows?.volume &&
            arrowTop !== null &&
            !planes.some((plane) => plane.values) &&
            !surface?.values
    );
    const colormap = $derived(
        ui.fieldColormap(diverging && !arrowScale ? 'diverging' : 'sequential')
    );
    const range = $derived.by<[number, number]>(() => {
        if (fixed) return fixed;
        if (surface?.values) return mapRange(surface.values, diverging);
        const shown = planes.filter((plane) => plane.values);
        if (!shown.length) return [0, 1];
        const all = new Float64Array(shown.reduce((sum, p) => sum + p.values!.length, 0));
        let at = 0;
        for (const plane of shown) {
            all.set(plane.values!, at);
            at += plane.values!.length;
        }
        return mapRange(all, diverging);
    });

    // Arrows by level are colored by it too, in dB under the top.
    const scale = $derived(
        arrowScale && arrows
            ? arrows.db != null
                ? {
                      range: [arrows.db, 0],
                      name: arrows.name,
                      unit: `dB re ${formatValue(arrowTop ?? 1)} ${arrows.unit}`
                  }
                : { range: [0, arrowTop ?? 1], name: arrows.name, unit: arrows.unit }
            : { range, name: valueName, unit: valueUnit }
    );

    const box = $derived({
        min: AXES.map((a) => grid[a][0]) as [number, number, number],
        max: AXES.map((a) => grid[a][grid[a].length - 1]) as [number, number, number]
    });

    // Rebuilding the objects only when the box changes, not with each frame's grid.
    const boxKey = $derived(JSON.stringify(box));

    let renderer: THREE.WebGLRenderer | null = null;
    let view: ViewCamera | null = null;
    let orthographic = $state(false);
    /** The axes switch and the nodes hidden, as every section's view has them. */
    const showAxes = $derived(viewSwitches(details.id).axes);
    const hiddenNodes = $derived(ui.hidden(details.id));
    const hidden = (id: number) => hiddenNodes.some((node) => isWithin(details, id, node));
    /** World to view rotation, for the view cube. */
    let turn = $state<number[]>(new THREE.Matrix4().elements);
    const scene = new THREE.Scene();
    scene.add(new THREE.HemisphereLight(0xffffff, 0x666677, 2.2));
    const sun = new THREE.DirectionalLight(0xffffff, 1.4);
    sun.position.set(0.6, -1, 1.4);
    scene.add(sun);
    let structure = new THREE.Group();
    const fields = new THREE.Group();
    let arrowMesh: THREE.InstancedMesh | null = null;
    const isoGroup = new THREE.Group();
    scene.add(isoGroup);

    /** The isosurfaces' levels, in the values' unit: one at each sign of a signed range. */
    const isoLevels = $derived.by(() => {
        if (!iso) return [];
        const [low, high] = range;
        if (diverging) {
            const top = Math.max(Math.abs(low), Math.abs(high));
            return [iso.level * top, -iso.level * top];
        }
        return [low + iso.level * (high - low)];
    });

    const streamGroup = new THREE.Group();
    scene.add(streamGroup);

    const volumeFog = new VolumeFog();
    volumeFog.mesh.visible = false;
    scene.add(volumeFog.mesh);
    $effect(() => () => volumeFog.dispose());
    /** What the fog shows now. */
    let fogShown = '';
    function buildFog() {
        if (!fog) {
            volumeFog.mesh.visible = false;
            fogShown = '';
            return;
        }
        const shown = `${fog.key ?? Math.random()}:${range}:${diverging}:${colormap}:${dark}`;
        if (shown !== fogShown || !volumeFog.mesh.visible) {
            fogShown = shown;
            volumeFog.update(grid, fog.values(), range, diverging, fog.skip, colormap, dark);
        }
        volumeFog.look(fog.density, fog.from);
    }

    // Field lines and isosurfaces take a few hundred milliseconds each over a large volume:
    // a worker makes them while the field plays, and those of each phase are kept, so a
    // period plays smoothly once it has played once. Until the next is made, the last stays.
    const CACHED = 120;
    let worker: FieldGeometry | null = null;
    const geometryWorker = () => (worker ??= new FieldGeometry());
    // Isosurfaces have a worker of their own, so field lines do not hold them up.
    let surfaceWorker: FieldGeometry | null = null;
    const isoWorker = () => (surfaceWorker ??= new FieldGeometry());
    // Field lines take about 100 ms a phase over a large volume, more than a frame: a few
    // workers make the period's phases side by side, each holding the field.
    const LINE_WORKERS = Math.max(1, Math.min(3, (navigator.hardwareConcurrency || 2) - 2));
    const lineWorkers: FieldGeometry[] = [];
    let nextLineWorker = 0;
    const lineWorker = () => {
        const n = nextLineWorker++ % LINE_WORKERS;
        if (n === 0) return geometryWorker();
        return (lineWorkers[n] ??= new FieldGeometry());
    };
    $effect(() => () => {
        worker?.destroy();
        surfaceWorker?.destroy();
        lineWorkers.forEach((other) => other?.destroy());
    });

    const streamMaterial = new THREE.LineBasicMaterial({ vertexColors: true });
    let streamShown: THREE.BufferGeometry | null = null;
    const streamLane: Lane<THREE.BufferGeometry> = new Lane(
        CACHED,
        (geometry) => {
            if (streamShown && streamShown !== geometry && !streamLane.has(streamShown))
                streamShown.dispose();
            streamShown = geometry;
            streamGroup.clear();
            if (geometry?.getAttribute('position'))
                streamGroup.add(new THREE.LineSegments(geometry, streamMaterial));
            render();
        },
        (geometry) => geometry !== streamShown && geometry.dispose(),
        LINE_WORKERS
    );

    let isoShown: THREE.BufferGeometry[] | null = null;
    const isoLane: Lane<THREE.BufferGeometry[]> = new Lane(
        CACHED,
        (geometries) => {
            if (isoShown && isoShown !== geometries && !isoLane.has(isoShown))
                dropGeometries(isoShown);
            isoShown = geometries;
            drawIso();
            render();
        },
        (geometries) => geometries !== isoShown && dropGeometries(geometries)
    );
    const dropGeometries = (geometries: THREE.BufferGeometry[]) =>
        geometries.forEach((geometry) => geometry.dispose());
    // Another grid makes them stale.
    $effect(() => {
        void grid;
        streamLane.clear();
        isoLane.clear();
    });

    /** The field lines, colored by strength on the sequential colors, the strongest full;
     * a snapshot's next phases are made ahead. */
    function buildStreams() {
        if (!streams) return streamLane.stop();
        const { fields, skip, count, key, phase } = streams;
        const sequential = ui.fieldColormap('sequential');
        const shade = dark;
        const at = grid;
        const make = (phase: number) => async () => {
            const made = lineWorker();
            const segments = await made.streams(
                made.volume(at, fields, skip),
                phase,
                count,
                sequential,
                shade
            );
            if (!segments) return null;
            const geometry = new THREE.BufferGeometry();
            if (!segments.positions.length) return geometry;
            geometry.setAttribute('position', new THREE.BufferAttribute(segments.positions, 3));
            geometry.setAttribute('color', new THREE.BufferAttribute(segments.colors, 3));
            return geometry;
        };
        if (!key) return streamLane.want('~', make(phase));
        const keyOf = (phase: number) => `${key}:${phase}:${count}:${sequential}:${shade}`;
        const phases = Array.from(streams.phases ?? []);
        const from = phases.indexOf(phase);
        const ahead =
            from < 0
                ? []
                : [...phases.slice(from + 1), ...phases.slice(0, from)].map((later) => ({
                      key: keyOf(later),
                      make: make(later)
                  }));
        streamLane.want(keyOf(phase), make(phase), ahead);
    }

    function buildIso() {
        if (!iso || !isoLevels.length) return isoLane.stop();
        const levels = [...isoLevels];
        const { values, skip, key, field } = iso;
        const at = grid;
        const meshes = (surfaces: IsoSurface[]) =>
            surfaces.map(({ positions, index, normals }) => {
                const geometry = new THREE.BufferGeometry();
                if (!index.length) return geometry;
                geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
                geometry.setAttribute('normal', new THREE.BufferAttribute(normals, 3));
                geometry.setIndex(new THREE.BufferAttribute(index, 1));
                return geometry;
            });
        if (!field) {
            isoLane.want(key ? `${key}:${levels.join(',')}` : '~', async () =>
                meshes(await isoWorker().iso(at, values(), skip, levels))
            );
            return;
        }
        // The worker holds the field and works each phase out itself, the next ones ahead.
        const make = (phase: number) => async () => {
            const made = isoWorker();
            const surfaces = await made.isoField(
                made.volume(at, field.fields, skip),
                { ...field.value, phase },
                levels
            );
            return surfaces && meshes(surfaces);
        };
        const keyOf = (phase: number) => `${field.key}:${phase}:${levels.join(',')}`;
        const phase = field.value.phase;
        const phases = field.value.part === 'phase' ? Array.from(field.phases ?? []) : [];
        const from = phases.indexOf(phase);
        const ahead =
            from < 0
                ? []
                : [...phases.slice(from + 1), ...phases.slice(0, from)].map((later) => ({
                      key: keyOf(later),
                      make: make(later)
                  }));
        isoLane.want(keyOf(phase), make(phase), ahead);
    }

    /** The isosurfaces made last, colored at the levels shown. */
    function drawIso() {
        isoGroup.traverse((node) =>
            ((node as THREE.Mesh).material as THREE.Material | undefined)?.dispose()
        );
        isoGroup.clear();
        if (!isoShown) return;
        const [low, high] = range;
        for (const [k, level] of isoLevels.entries()) {
            const geometry = isoShown[k];
            if (!geometry?.getAttribute('position')) continue;
            const [r, g, b] = colormapColor((level - low) / (high - low || 1), colormap, dark);
            isoGroup.add(
                new THREE.Mesh(
                    geometry,
                    new THREE.MeshLambertMaterial({
                        color: new THREE.Color().setRGB(
                            r / 255,
                            g / 255,
                            b / 255,
                            THREE.SRGBColorSpace
                        ),
                        transparent: true,
                        opacity: 0.6,
                        side: THREE.DoubleSide,
                        depthWrite: false
                    })
                )
            );
        }
    }
    /** The glyphs kept a readable size on screen as the camera moves. */
    let loadSymbols: THREE.Object3D[] = [];

    /** Ports, sources and elements as the geometry shows them, in each copy. */
    function addLoads() {
        loadSymbols = [];
        const wire = themeColor('--color-muted');
        const value = (info: ExprInfo | undefined | null) => (info ? constant(info.value) : null);
        const point = (p: PointExprInfo | undefined | null): Vec3 | null => {
            const xyz = [value(p?.x), value(p?.y), value(p?.z)];
            return xyz.some((v) => v == null) ? null : (xyz as Vec3);
        };
        for (const load of loadsOf(withPlacedLoads(details))) {
            const start = point(load.position);
            const last = load.end ? point(load.end) : null;
            if (!start || !last) continue;
            for (const map of load.copies) {
                const [a, b] = [start, last].map((p) => new THREE.Vector3(...apply3(map, p)));
                const symbol = loadSymbol(load.kind, a, b);
                if (!symbol) continue;
                structure.add(symbol);
                loadSymbols.push(symbol);
                for (const end of [a, b]) {
                    const dot = terminal(end, symbolColor(load.kind));
                    structure.add(dot);
                    loadSymbols.push(dot);
                }
                for (const line of leadLines(
                    symbol,
                    devicePlace(a, b).points,
                    new THREE.LineBasicMaterial({
                        color: wire,
                        depthTest: false,
                        transparent: true
                    })
                )) {
                    line.renderOrder = 2;
                    structure.add(line);
                }
            }
        }
        // Plane waves, waveguide ports and current densities the job drove.
        const outer = extent3d(details)?.outer ?? box;
        for (const excitation of details.excitations) {
            if (driven && !driven.includes(excitation.id)) continue;
            for (const mark of excitationMarks(excitation.kind, outer, GLYPH_COLORS.port))
                structure.add(mark);
        }
    }

    scene.add(structure, fields);
    /** Until the camera is turned, panned or zoomed, it follows the view's size. */
    let placed = false;

    const render = () => {
        if (!renderer || !view) return;
        turn = view.turn();
        keepVisible(loadSymbols, view.camera, renderer.domElement.clientHeight);
        renderer.render(scene, view.camera);
    };

    function project(ortho: boolean) {
        if (!view) return;
        view.project(ortho);
        orthographic = ortho;
        placed = true;
        render();
        readProbe();
    }

    // The field under the pointer, on the first plane it shows through to.
    const raycaster = new THREE.Raycaster();
    let pointer: THREE.Vector2 | null = null;
    let probe = $state<{
        at: number[];
        value: number;
        color: string;
        /** The vector's components, when the planes show it whole. */
        components: number[] | null;
        /** The surface's normal there, out of the conductor. */
        normal?: number[];
    } | null>(null);

    function readProbe() {
        probe = null;
        if (!pointer || !view) return;
        scene.updateMatrixWorld();
        raycaster.setFromCamera(pointer, view.camera);
        if (surfaceMesh && surface) {
            const hit = raycaster.intersectObject(surfaceMesh, false)[0];
            if (hit?.faceIndex == null) return;
            const cell = hit.faceIndex;
            const value = surface.values ? Number(surface.values[cell]) : NaN;
            const color = surfaceMesh.geometry.getAttribute('color');
            const rgb = new THREE.Color(
                color.getX(3 * cell),
                color.getY(3 * cell),
                color.getZ(3 * cell)
            ).getStyle(THREE.SRGBColorSpace);
            const vectors = vectorColors ? surface.vectors : null;
            const components = vectors
                ? AXES.map((axis) => Number(vectors[axis]?.[cell] ?? 0))
                : null;
            const normal = [0, 1, 2].map((a) => Number(surface.normals[3 * cell + a]));
            // On the triangle itself, not where its offset outward puts it.
            const at = hit.point.toArray().map((v, a) => v - normal[a] * surfaceLift);
            probe = { at, value, color: rgb, components, normal };
            return;
        }
        const owners = new Map([...quads].map(([normal, quad]) => [quad.mesh, normal]));
        for (const hit of raycaster.intersectObjects([...owners.keys()], false)) {
            const normal = owners.get(hit.object as THREE.Mesh);
            const quad = normal && quads.get(normal);
            const plane = planes.find((p) => p.normal === normal);
            if (!normal || !quad || !plane?.values || !hit.uv) continue;
            const { width: w, height: h } = quad.context.canvas;
            const px = Math.min(w - 1, Math.floor(hit.uv.x * w));
            const py = Math.min(h - 1, Math.floor((1 - hit.uv.y) * h));
            // A clear pixel (a conductor) lets the pointer through to what is behind.
            const [r, g, b, alpha] = quad.context.getImageData(px, py, 1, 1).data;
            if (alpha < 128) continue;
            const [across, up] = planeAxes[normal];
            const xs = grid[across];
            const zs = grid[up];
            const a = xs[0] + hit.uv.x * (xs[xs.length - 1] - xs[0]);
            const c = zs[0] + hit.uv.y * (zs[zs.length - 1] - zs[0]);
            const region = quad.materials
                ? quad.materials.ids[py * w + px]
                : plane.regions
                  ? plane.regions[nearest(xs, a) * zs.length + nearest(zs, c)]
                  : null;
            const value = valueAt(
                plane.values,
                xs,
                zs,
                a,
                c,
                ui.fieldSmooth,
                plane.regions,
                region
            );
            // On the plane exactly, not where rounding puts the hit.
            const at = hit.point.toArray();
            at[AXES.indexOf(normal)] = grid[normal][plane.index];
            const vectors = vectorColors ? plane.vectors : null;
            const components = vectors
                ? AXES.map((axis) => {
                      const of = vectors[axis];
                      return of
                          ? valueAt(of, xs, zs, a, c, ui.fieldSmooth, plane.regions, region)
                          : 0;
                  })
                : null;
            // Rounding leaves crumbs where a component is zero.
            const largest = Math.max(...(components ?? []).map(Math.abs));
            const cleaned = components?.map((v) => (Math.abs(v) < 1e-9 * largest ? 0 : v));
            probe = { at, value, color: `rgb(${r} ${g} ${b})`, components: cleaned ?? null };
            return;
        }
    }

    function movePointer(event: PointerEvent) {
        const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect();
        pointer = new THREE.Vector2(
            ((event.clientX - bounds.left) / bounds.width) * 2 - 1,
            -((event.clientY - bounds.top) / bounds.height) * 2 + 1
        );
        readProbe();
    }

    function leavePointer() {
        pointer = null;
        probe = null;
    }

    function themeColor(name: string): THREE.Color {
        const css = getComputedStyle(host).getPropertyValue(name).trim();
        const context = document.createElement('canvas').getContext('2d')!;
        context.fillStyle = css || '#888';
        return new THREE.Color().setStyle(context.fillStyle);
    }

    function dispose(group: THREE.Object3D) {
        group.traverse((node) => {
            const mesh = node as THREE.Mesh;
            mesh.geometry?.dispose();
            const materials = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
            for (const material of materials) {
                (material as THREE.MeshBasicMaterial | undefined)?.map?.dispose();
                material?.dispose();
            }
        });
    }

    /** The objects, see-through so the field shows inside them, and the volume's box. */
    function buildStructure() {
        if (!host) return;
        scene.remove(structure);
        dispose(structure);
        structure = new THREE.Group();
        scene.add(structure);
        scene.background = themeColor('--color-inset');
        const size = box.max.map((max, a) => max - box.min[a]);
        const outline = new THREE.LineSegments(
            new THREE.EdgesGeometry(
                new THREE.BoxGeometry(
                    ...(size.map((s) => Math.max(s, 1e-9)) as [number, number, number])
                )
            ),
            new THREE.LineBasicMaterial({ color: themeColor('--color-line-strong') })
        );
        outline.position.set(
            ...(box.min.map((min, a) => min + size[a] / 2) as [number, number, number])
        );
        structure.add(outline);
        if (showAxes) {
            const axes = labeledAxes(0.2 * Math.max(...size));
            axes.position.set(...box.min);
            structure.add(axes);
        }
        if (!ui.structure.show) return;
        const edges = themeColor('--color-fg');
        const extruded = details.domain.dimension === 'two';
        const bodies = extruded
            ? placedBodies(details, (object) => {
                  const profile = shapeOutline(object.shape);
                  return (
                      profile && {
                          kind: 'extrusion',
                          axis: 'y',
                          from: box.min[1],
                          to: box.max[1],
                          profile,
                          taper: 0
                      }
                  );
              })
            : placedBodies(details);
        for (const { node, material: fill, tree } of bodies) {
            if (hidden(node.id)) continue;
            const material = details.materials.find((m) => m.id === fill);
            const { r, g, b } = material?.rgba ?? { r: 160, g: 160, b: 160 };
            const pieces: [THREE.BufferGeometry, THREE.Matrix4][] = [];
            try {
                const parts = unionSolids(tree);
                if (parts)
                    for (const part of parts)
                        pieces.push([geometryOf(part.solid), matrixOf(part.world)]);
                else pieces.push([treeGeometry(tree), new THREE.Matrix4()]);
            } catch {
                continue;
            }
            for (const [geometry, matrix] of pieces) {
                const mesh = new THREE.Mesh(
                    geometry,
                    new THREE.MeshStandardMaterial({
                        color: new THREE.Color(`rgb(${r}, ${g}, ${b})`),
                        transparent: true,
                        opacity: Math.max(ui.structure.opacity * 0.6, 0.02),
                        depthWrite: false,
                        side: THREE.DoubleSide,
                        roughness: 0.75
                    })
                );
                mesh.applyMatrix4(matrix);
                structure.add(mesh);
                const lines = new THREE.LineSegments(
                    new THREE.EdgesGeometry(geometry, 30),
                    new THREE.LineBasicMaterial({ color: edges, transparent: true, opacity: 0.45 })
                );
                lines.applyMatrix4(matrix);
                structure.add(lines);
            }
        }
        if (!extruded) addLoads();
        // Sheets as flat polygons, wires as lines.
        if (extruded) return;
        for (const { node, pieces, faces } of shownConductors(details)) {
            if (hidden(node.id)) continue;
            const material = details.materials.find(
                (m) => m.id === conductorMaterial(details, node)
            );
            const { r, g, b } = material?.rgba ?? { r: 160, g: 160, b: 160 };
            const color = new THREE.Color(`rgb(${r}, ${g}, ${b})`);
            const line = (points: Vec3[]) =>
                new THREE.BufferGeometry().setFromPoints(
                    points.map((p) => new THREE.Vector3(...p))
                );
            if (node.kind === 'wire') {
                for (const points of pieces) {
                    structure.add(
                        new THREE.Line(line(points), new THREE.LineBasicMaterial({ color }))
                    );
                }
                continue;
            }
            for (const face of faces) {
                structure.add(
                    new THREE.Mesh(
                        sheetGeometry(face.outer, face.holes),
                        new THREE.MeshStandardMaterial({
                            color,
                            transparent: true,
                            opacity: Math.max(ui.structure.opacity, 0.15),
                            depthWrite: false,
                            side: THREE.DoubleSide,
                            roughness: 0.6
                        })
                    )
                );
            }
            for (const points of pieces) {
                structure.add(
                    new THREE.LineLoop(
                        line(points),
                        new THREE.LineBasicMaterial({
                            color: edges,
                            transparent: true,
                            opacity: 0.45
                        })
                    )
                );
            }
        }
    }

    type Quad = {
        mesh: THREE.Mesh;
        context: CanvasRenderingContext2D;
        texture: THREE.CanvasTexture;
        /** What the quad was built for; another needs a new one. */
        key: string;
        /** The geometry's material at each texel, and the project it is of. */
        materials?: { of: ProjectDetails; ids: ArrayLike<number> };
    };
    /** The quad of each plane shown, kept while only its values change, as they do when a series plays. */
    const quads = new Map<Axis3, Quad>();

    function removeQuad(normal: Axis3) {
        const quad = quads.get(normal);
        if (!quad) return;
        fields.remove(quad.mesh);
        dispose(quad.mesh);
        quads.delete(normal);
    }

    const isolineGroup = new THREE.Group();
    fields.add(isolineGroup);

    /** A plane's isolines, as segments in the volume. */
    function planeIsolines(plane: FieldPlane, levels: number[]) {
        if (!plane.values) return;
        const [across, up] = planeAxes[plane.normal];
        const skip =
            plane.regions && blank?.size ? (node: number) => blank.has(plane.regions![node]) : null;
        const flat = isolines(plane.values, grid[across], grid[up], levels, skip);
        if (!flat.length) return;
        const [a, u, n] = [across, up, plane.normal].map((axis) => AXES.indexOf(axis));
        const at = grid[plane.normal][plane.index];
        const positions = new Float32Array((flat.length / 2) * 3);
        for (let p = 0; p < flat.length / 2; p++) {
            positions[3 * p + a] = flat[2 * p];
            positions[3 * p + u] = flat[2 * p + 1];
            positions[3 * p + n] = at;
        }
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
        isolineGroup.add(
            new THREE.LineSegments(
                geometry,
                new THREE.LineBasicMaterial({
                    // Dark in either theme: they lie on the colors, which are bright.
                    color: 0x000000,
                    transparent: true,
                    opacity: 0.6
                })
            )
        );
    }

    /** Each plane as a quad textured with its values, at its place in the volume. */
    function buildFields() {
        dispose(isolineGroup);
        isolineGroup.clear();
        const levels = isolineCount && !vectorColors ? isolineLevels(range, isolineCount) : [];
        const shown = new Set<Axis3>();
        for (const plane of planes) {
            if (!plane.values) continue;
            const [across, up] = planeAxes[plane.normal];
            const xs = grid[across];
            const zs = grid[up];
            const spanA = xs[xs.length - 1] - xs[0];
            const spanB = zs[zs.length - 1] - zs[0];
            if (!(spanA > 0 && spanB > 0)) continue;
            shown.add(plane.normal);
            // Enough texels to blend smoothly between the nodes, no more.
            const texels = Math.min(MAX_TEXELS, Math.max(64, 12 * Math.max(xs.length, zs.length)));
            const scale = texels / Math.max(spanA, spanB);
            const w = Math.max(2, Math.round(spanA * scale));
            const h = Math.max(2, Math.round(spanB * scale));
            const at = grid[plane.normal][plane.index];
            const key = [w, h, at, xs[0], spanA, zs[0], spanB, ui.fieldSmooth].join();
            let quad = quads.get(plane.normal);
            if (quad?.key !== key) {
                removeQuad(plane.normal);
                const canvas = document.createElement('canvas');
                canvas.width = w;
                canvas.height = h;
                const texture = new THREE.CanvasTexture(canvas);
                texture.colorSpace = THREE.SRGBColorSpace;
                if (!ui.fieldSmooth) texture.magFilter = THREE.NearestFilter;
                const mesh = new THREE.Mesh(
                    new THREE.PlaneGeometry(spanA, spanB),
                    // Conductors' texels are clear: the objects show through.
                    new THREE.MeshBasicMaterial({
                        map: texture,
                        side: THREE.DoubleSide,
                        alphaTest: 0.5,
                        // Behind the isolines drawn in it.
                        polygonOffset: true,
                        polygonOffsetFactor: 1,
                        polygonOffsetUnits: 1
                    })
                );
                // The quad's x and y along the plane's axes, its normal along the plane's.
                const basis = (axis: Axis3) =>
                    new THREE.Vector3(...AXES.map((a) => (a === axis ? 1 : 0)));
                mesh.matrix.makeBasis(basis(across), basis(up), basis(plane.normal));
                const center = new THREE.Vector3();
                center.setComponent(AXES.indexOf(across), xs[0] + spanA / 2);
                center.setComponent(AXES.indexOf(up), zs[0] + spanB / 2);
                center.setComponent(AXES.indexOf(plane.normal), at);
                mesh.matrix.setPosition(center);
                mesh.matrixAutoUpdate = false;
                fields.add(mesh);
                quad = { mesh, context: canvas.getContext('2d')!, texture, key };
                quads.set(plane.normal, quad);
            }
            if (plane.regions && quad.materials?.of !== details) {
                const span: PlaneSpan = {
                    across: [xs[0], xs[xs.length - 1]],
                    up: [zs[0], zs[zs.length - 1]]
                };
                const ids = sectionMaterials(details, plane.normal, at, span, w, h);
                quad.materials = { of: details, ids };
            }
            const pixels = rasterize(
                plane.values,
                xs,
                zs,
                w,
                h,
                range,
                colormap,
                dark,
                ui.fieldSmooth,
                plane.regions,
                blank,
                plane.regions ? (quad.materials?.ids ?? null) : null,
                vectorColors && plane.vectors ? { ...plane.vectors, colors: vectorColors } : null
            );
            quad.context.putImageData(new ImageData(pixels, w, h), 0, 0);
            quad.texture.needsUpdate = true;
            if (levels.length) planeIsolines(plane, levels);
        }
        for (const normal of AXES) if (!shown.has(normal)) removeQuad(normal);
        buildSurface();
        buildArrows();
        render();
        readProbe();
    }

    let surfaceMesh: THREE.Mesh | null = null;
    /** What the surface's mesh was built for, and its corners' cells for blending. */
    let surfaceBuilt: {
        vertices: ArrayLike<number>;
        corners: ReturnType<typeof cornerCells>;
    } | null = null;
    /** How far the surface's triangles stand out of the conductor, so that both faces of a
     * thin sheet show and the objects' own faces do not cover them. */
    let surfaceLift = 0;

    function removeSurface() {
        if (!surfaceMesh) return;
        fields.remove(surfaceMesh);
        dispose(surfaceMesh);
        surfaceMesh = null;
        surfaceBuilt = null;
    }

    /** The surface's triangles, each colored by its value, or blended at its corners within
     * its face when interpolating. */
    function buildSurface() {
        if (!surface) {
            removeSurface();
            return;
        }
        const count = Math.floor(surface.cells.length / 3);
        if (surfaceBuilt?.vertices !== surface.vertices) {
            removeSurface();
            surfaceLift = 2e-3 * Math.max(...box.max.map((max, a) => max - box.min[a]), 1e-9);
            const positions = new Float32Array(9 * count);
            for (let c = 0; c < count; c++)
                for (let k = 0; k < 3; k++) {
                    const v = surface.cells[3 * c + k];
                    for (let a = 0; a < 3; a++)
                        positions[9 * c + 3 * k + a] =
                            surface.vertices[3 * v + a] + surfaceLift * surface.normals[3 * c + a];
                }
            const geometry = new THREE.BufferGeometry();
            geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
            geometry.setAttribute(
                'color',
                new THREE.BufferAttribute(new Float32Array(9 * count), 3)
            );
            surfaceMesh = new THREE.Mesh(
                geometry,
                new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide })
            );
            fields.add(surfaceMesh);
            surfaceBuilt = { vertices: surface.vertices, corners: cornerCells(surface) };
        }
        const colors = surfaceMesh!.geometry.getAttribute('color') as THREE.BufferAttribute;
        const values = surface.values;
        const corners =
            values && ui.fieldSmooth && !vectorColors
                ? cornerValues(surfaceBuilt!.corners, values)
                : null;
        const [low, high] = range;
        const color = new THREE.Color();
        const empty = themeColor('--color-line-strong');
        const vectors = vectorColors ? surface.vectors : null;
        for (let c = 0; c < count; c++)
            for (let k = 0; k < 3; k++) {
                const corner = 3 * c + k;
                const value = corners ? corners[corner] : values ? Number(values[c]) : NaN;
                let rgb: [number, number, number] | null = null;
                if (vectors && vectorColors)
                    rgb = vectorColor(
                        ...(AXES.map((axis) => Number(vectors[axis]?.[c] ?? 0)) as [
                            number,
                            number,
                            number
                        ]),
                        high,
                        vectorColors,
                        dark
                    );
                else if (Number.isFinite(value))
                    rgb = colormapColor(
                        Math.min(Math.max((value - low) / (high - low || 1), 0), 1),
                        colormap,
                        dark
                    );
                if (rgb)
                    color.setRGB(rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, THREE.SRGBColorSpace);
                else color.copy(empty);
                colors.setXYZ(corner, color.r, color.g, color.b);
            }
        colors.needsUpdate = true;
    }

    /** An arrow one long along +y, centered: a thin shaft and a cone. */
    function arrowGeometry(): THREE.BufferGeometry {
        const shaft = new THREE.CylinderGeometry(0.05, 0.05, 0.6, 8);
        shaft.translate(0, -0.2, 0);
        const head = new THREE.ConeGeometry(0.17, 0.4, 12);
        head.translate(0, 0.3, 0);
        const arrow = mergeGeometries([shaft, head])!;
        shaft.dispose();
        head.dispose();
        return arrow;
    }

    /** The field's direction on each plane, sampled on a regular lattice at the nearest node;
     * none in conductors, where the field is weak or where it is unknown. */
    function buildArrows() {
        if (arrowMesh) {
            scene.remove(arrowMesh);
            dispose(arrowMesh);
            arrowMesh = null;
        }
        arrowTop = null;
        if (!arrows) return;
        type Sample = { at: THREE.Vector3; v: THREE.Vector3; spacing: number };
        const samples: Sample[] = [];
        const add = (at: THREE.Vector3, v: THREE.Vector3, spacing: number) => {
            if (![v.x, v.y, v.z].every(Number.isFinite)) return;
            samples.push({ at, v, spacing });
        };
        const volume = arrows.volume;
        if (surface?.vectors) {
            // On the surface's cells, a little out of it, along the current.
            const vectors = surface.vectors;
            const spans = box.max.map((max, a) => max - box.min[a]);
            const spacing = Math.max(...spans) / arrows.density;
            const centers = centroids(surface);
            for (const cell of arrowCells(centers, surface.normals, spacing)) {
                const lift = 0.15 * spacing;
                const at = new THREE.Vector3(
                    ...[0, 1, 2].map(
                        (a) => centers[3 * cell + a] + lift * surface.normals[3 * cell + a]
                    )
                );
                add(
                    at,
                    new THREE.Vector3(...AXES.map((c) => Number(vectors[c]?.[cell] ?? 0))),
                    spacing
                );
            }
        } else if (volume) {
            // A lattice through the volume, each arrow at its nearest node.
            const spans = AXES.map((a) => grid[a][grid[a].length - 1] - grid[a][0]);
            const spacing = Math.max(...spans) / arrows.density;
            const counts = spans.map((span) =>
                span > 0 ? Math.max(1, Math.round(span / spacing)) : 1
            );
            const [, ny, nz] = AXES.map((a) => grid[a].length);
            for (let i = 0; i < counts[0]; i++)
                for (let j = 0; j < counts[1]; j++)
                    for (let k = 0; k < counts[2]; k++) {
                        const at = new THREE.Vector3(
                            ...[i, j, k].map(
                                (n, a) => grid[AXES[a]][0] + ((n + 0.5) * spans[a]) / counts[a]
                            )
                        );
                        const [ni, nj, nk] = AXES.map((a, c) =>
                            nearest(grid[a], at.getComponent(c))
                        );
                        const node = (ni * ny + nj) * nz + nk;
                        if (volume.regions && blank?.has(volume.regions[node])) continue;
                        add(at, new THREE.Vector3(...volume.at(node)), spacing);
                    }
        } else {
            for (const plane of planes) {
                const vectors = plane.vectors;
                if (!vectors) continue;
                const [across, up] = planeAxes[plane.normal];
                const xs = grid[across];
                const zs = grid[up];
                const spanA = xs[xs.length - 1] - xs[0];
                const spanB = zs[zs.length - 1] - zs[0];
                if (!(spanA > 0 && spanB > 0)) continue;
                const spacing = Math.max(spanA, spanB) / arrows.density;
                const along = Math.max(1, Math.round(spanA / spacing));
                const upward = Math.max(1, Math.round(spanB / spacing));
                for (let i = 0; i < along; i++) {
                    for (let k = 0; k < upward; k++) {
                        const a = xs[0] + ((i + 0.5) * spanA) / along;
                        const b = zs[0] + ((k + 0.5) * spanB) / upward;
                        const node = nearest(xs, a) * zs.length + nearest(zs, b);
                        if (plane.regions && blank?.has(plane.regions[node])) continue;
                        const at = new THREE.Vector3();
                        at.setComponent(AXES.indexOf(across), a);
                        at.setComponent(AXES.indexOf(up), b);
                        at.setComponent(
                            AXES.indexOf(plane.normal),
                            grid[plane.normal][plane.index]
                        );
                        const v = new THREE.Vector3(
                            ...AXES.map((c) => Number(vectors[c]?.[node] ?? 0))
                        );
                        add(at, v, spacing);
                    }
                }
            }
        }
        // As the color range: a spike at a gap or an edge would leave the
        // rest too short to show.
        const top =
            arrows.top && arrows.top > 0
                ? arrows.top
                : samples.length
                  ? mapRange(
                        samples.map(({ v }) => v.length()),
                        false
                    )[1]
                  : 0;
        if (!(top > 0)) return;
        if (volume) arrowTop = top;
        // The weakest would only clutter, more so through a volume: on a dB scale those under
        // its floor.
        const db = arrows.db ?? null;
        const span = db !== null ? Math.max(-db, 1) : 1;
        const weakest = (db !== null ? 10 ** (db / 20) : volume ? 0.08 : 0.03) * top;
        const kept = samples.filter(({ v }) => v.length() > weakest);
        if (!kept.length) return;
        const mesh = new THREE.InstancedMesh(
            arrowGeometry(),
            new THREE.MeshStandardMaterial({
                color: volume ? 0xffffff : 0x17191c,
                roughness: 0.6
            }),
            kept.length
        );
        const yAxis = new THREE.Vector3(0, 1, 0);
        const matrix = new THREE.Matrix4();
        const turn = new THREE.Quaternion();
        const color = new THREE.Color();
        const sequential = ui.fieldColormap('sequential');
        kept.forEach(({ at, v, spacing }, i) => {
            const strength = Math.min(v.length() / top, 1);
            const full = 0.9 * spacing;
            const level = Math.max(0, 1 + (20 * Math.log10(strength)) / span);
            const length = full * (arrows.length === 'fixed' ? 1 : db !== null ? level : strength);
            // Short arrows keep some width, so they still show, and their color.
            const width = Math.max(length, 0.4 * full);
            turn.setFromUnitVectors(yAxis, v.clone().normalize());
            matrix.compose(at, turn, new THREE.Vector3(width, length, width));
            mesh.setMatrixAt(i, matrix);
            if (volume) {
                const [r, g, b] = colormapColor(db !== null ? level : strength, sequential, dark);
                mesh.setColorAt(i, color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace));
            }
        });
        mesh.instanceMatrix.needsUpdate = true;
        if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
        arrowMesh = mesh;
        scene.add(mesh);
    }

    function fit() {
        if (!view) return;
        view.fit(box);
        placed = false;
        render();
    }

    function resize() {
        if (!renderer || !view || width <= 0) return;
        renderer.setSize(width, viewHeight);
        view.resize(width, viewHeight);
        if (placed) render();
        else fit();
    }

    onMount(() => {
        renderer = new THREE.WebGLRenderer({ antialias: true });
        renderer.setPixelRatio(window.devicePixelRatio);
        host.appendChild(renderer.domElement);
        const camera = new ViewCamera(renderer.domElement);
        view = camera;
        camera.controls.addEventListener('start', () => (placed = true));
        camera.controls.addEventListener('change', () => {
            render();
            readProbe();
            if (placed) oncamera?.(camera.save());
        });
        renderer.domElement.addEventListener('pointermove', movePointer);
        renderer.domElement.addEventListener('pointerleave', leavePointer);
        resize();
        const saved = untrack(() => savedCamera);
        if (saved) {
            camera.restore(saved);
            orthographic = camera.orthographic;
            placed = true;
            render();
        }
        return () => {
            camera.dispose();
            dispose(structure);
            dispose(fields);
            surfaceMesh = null;
            if (arrowMesh) dispose(arrowMesh);
            renderer?.dispose();
            renderer?.domElement.remove();
            renderer = null;
        };
    });

    $effect(() => {
        void [width, viewHeight];
        untrack(resize);
    });

    $effect(() => {
        void [details.geometry, details.materials, details.elements, details.excitations, driven];
        void [boxKey, dark];
        void details.geometry.filter(isBoard).map((node) => boardView(details, node));
        void [ui.structure.show, ui.structure.opacity, showAxes, hiddenNodes];
        untrack(() => {
            buildStructure();
            render();
        });
    });

    $effect(() => {
        void [planes, surface, vectorColors];
        void [range, colormap, dark, ui.fieldSmooth, grid, blank, arrows, isolineCount];
        untrack(buildFields);
    });

    $effect(() => {
        void [streams, dark, grid, ui.fieldColormap('sequential')];
        untrack(() => {
            buildStreams();
            render();
        });
    });

    $effect(() => {
        void [fog, range, diverging, colormap, dark, grid];
        untrack(() => {
            buildFog();
            render();
        });
    });

    $effect(() => {
        void [iso, isoLevels, range, colormap, dark, grid];
        untrack(() => {
            buildIso();
            render();
        });
    });
</script>

<!-- Everything stands over the view, which takes the whole area: the scale and readout at
the top left, the color bar at the left edge, the controls on the right, a player at the bottom. -->
<div
    class="group/view bg-inset relative min-w-0 overflow-hidden select-none"
    style:height="{viewHeight}px"
    bind:this={root}
    bind:clientWidth={width}>
    <div
        bind:this={host}
        class="absolute inset-0"
        role="presentation"
        title="Drag turns, right-drag pans, wheel zooms; lengths in {lengthUnit}">
    </div>
    <div
        class="pointer-events-none absolute top-1.5 left-1.5 grid max-w-[calc(100%-22rem)] justify-items-start gap-1 text-[11px] tabular-nums">
        {#if probe}
            <div class="bg-panel/80 rounded px-1.5 py-0.5">
                <span
                    class="border-line-strong mr-0.5 inline-block size-2.5 rounded-sm border align-[-1px]"
                    style:background={probe.color}>
                </span>
                <MathName name={valueName} /> =
                {#if probe.components}
                    ({probe.components.map((v) => formatValue(v)).join(', ')}), length
                {/if}
                {Number.isFinite(probe.value) ? formatValue(probe.value) : '—'}
                {valueUnit}
                <span class="text-muted">
                    at ({probe.at.map((v) => formatValue(v)).join(', ')}) {lengthUnit}
                    {#if probe.normal}
                        · n = ({probe.normal.map((v) => formatValue(v)).join(', ')})
                    {/if}
                </span>
            </div>
        {/if}
    </div>
    <div class="absolute top-24 bottom-24 left-2 flex">
        {#if vectorColors && !arrowScale}
            <div
                class="bg-panel/80 text-muted grid justify-items-center gap-1 self-start rounded p-1 text-[11px] tabular-nums">
                <VectorLegend colors={vectorColors} {dark} size={48} />
                <span>full at {formatValue(scale.range[1])}</span>
                <span class="text-faint">{scale.unit}</span>
            </div>
        {:else}
            <div
                class="bg-panel/80 text-muted flex flex-col items-center justify-between gap-1 rounded px-1 py-1 text-[11px] tabular-nums">
                <span>{formatValue(scale.range[1])}</span>
                <div
                    class="relative w-3 flex-1 rounded-sm"
                    role="img"
                    aria-label="Color scale of {scale.name}"
                    style:background={colormapGradient(colormap, dark)}>
                    {#if !arrowScale && scale.range[1] > scale.range[0]}
                        <!-- The isosurfaces' levels on the scale. -->
                        {#each isoLevels as level (level)}
                            {@const t =
                                (level - scale.range[0]) / (scale.range[1] - scale.range[0])}
                            <span
                                class="bg-fg absolute -inset-x-1.5 h-0.5 -translate-y-1/2"
                                style:top="{(1 - Math.min(Math.max(t, 0), 1)) * 100}%"
                                title="Isosurface at {formatValue(level)} {scale.unit}">
                            </span>
                        {/each}
                    {/if}
                    {#if limits && !arrowScale && range[1] > range[0]}
                        <LimitHandles
                            {range}
                            fixed={limits.fixed}
                            bottom={limits.bottom}
                            unit={scale.unit}
                            onlimit={(edge, value) => limits.onlimit(edge, value, range)} />
                    {:else if limits?.onarrows && arrowScale && arrows}
                        {@const db = arrows.db ?? null}
                        {@const onarrows = limits.onarrows}
                        <LimitHandles
                            range={[scale.range[0], scale.range[1]]}
                            fixed={limits.arrowsFixed ?? { top: false, bottom: false }}
                            bottom={db !== null}
                            unit={scale.unit}
                            onlimit={(edge, value) =>
                                onarrows(
                                    edge,
                                    value === null || edge === 'bottom' || db === null
                                        ? value
                                        : (arrowTop ?? 1) * 10 ** (value / 20)
                                )} />
                    {/if}
                    {#if probe && !arrowScale && Number.isFinite(probe.value) && scale.range[1] > scale.range[0]}
                        {@const t =
                            (probe.value - scale.range[0]) / (scale.range[1] - scale.range[0])}
                        <!-- Where the value under the pointer sits on the scale. -->
                        <span
                            class="border-fg bg-canvas/40 absolute -inset-x-1 h-1 -translate-y-1/2 rounded-sm border"
                            style:top="{(1 - Math.min(Math.max(t, 0), 1)) * 100}%">
                        </span>
                    {/if}
                </div>
                <span>{formatValue(scale.range[0])}</span>
                <span class="text-faint" title="The unit of the color scale">{scale.unit}</span>
            </div>
        {/if}
    </div>
    <button
        type="button"
        class={[
            'btn btn-ghost btn-sm bg-panel/80 absolute top-1.5 size-7 px-0',
            panel ? 'right-10' : 'right-1.5'
        ]}
        title="Fit the volume in the view"
        aria-label="Fit the view"
        onclick={fit}>
        <Icon icon={scan} class="size-3.5" />
    </button>
    <button
        type="button"
        class={[
            'btn btn-ghost btn-sm bg-panel/80 absolute top-1.5 size-7 px-0',
            panel ? 'right-[4.75rem]' : 'right-10',
            orthographic && 'text-accent'
        ]}
        title="Orthographic projection: {orthographic ? 'on' : 'off, perspective'}"
        aria-label="Orthographic projection"
        aria-pressed={orthographic}
        onclick={() => project(!orthographic)}>
        <Icon icon={boxIcon} class="size-3.5" />
    </button>
    <button
        type="button"
        class={[
            'btn btn-ghost btn-sm bg-panel/80 absolute top-1.5 size-7 px-0',
            panel ? 'right-[6.75rem]' : 'right-[4.25rem]',
            showAxes && 'text-accent'
        ]}
        title="Axes at the volume's corner: {showAxes ? 'shown' : 'hidden'}"
        aria-label="Axes"
        aria-pressed={showAxes}
        onclick={() => setViewSwitch(details.id, 'axes', !showAxes)}>
        <Icon icon={axisIcon} class="size-3.5" />
    </button>
    <!-- Above the player, and left of the panel while it is open. -->
    <div
        class={[
            'pointer-events-none absolute bottom-12 size-[120px]',
            panel && ui.viewPanel ? 'right-[19rem]' : 'right-1'
        ]}>
        <ViewCube
            {turn}
            {orthographic}
            onlook={(direction) => {
                placed = true;
                view?.look(new THREE.Vector3(...direction));
            }}
            ondrag={(dx, dy) => {
                placed = true;
                view?.orbit(dx, dy);
            }} />
    </div>
    {#if panel}
        <ViewPanel {mode}>{@render panel()}</ViewPanel>
    {/if}
    {#if overlay}
        <div class="absolute inset-x-0 bottom-0">{@render overlay()}</div>
    {/if}
</div>
