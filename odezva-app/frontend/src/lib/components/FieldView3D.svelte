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
    };
</script>

<script lang="ts">
    import ViewPanel from './ViewPanel.svelte';
    import { onMount, untrack, type Snippet } from 'svelte';
    import { fitToPane } from '$lib/fitPane';
    import * as THREE from 'three';
    import { labeledAxes } from '$lib/axes3d';
    import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
    import {
        mergeGeometries,
        mergeVertices
    } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
    import { isosurface } from '$lib/isosurface';
    import { streamlines, type Streamline } from '$lib/streamlines';
    import { isolineLevels, isolines } from '$lib/isolines';
    import Icon from '@iconify/svelte';
    import scan from '@iconify-icons/lucide/scan';
    import type { ProjectDetails } from '$lib/generated/editor/models';
    import { colormapColor, colormapGradient, type ColormapId } from '$lib/colormaps';
    import { mapRange, nearest, rasterize, valueAt } from '$lib/fieldMap';
    import { planeAxes, sectionMaterials, type PlaneSpan } from '$lib/fieldSlice';
    import { geometryOf, matrixOf, sheetGeometry, treeGeometry } from '$lib/solidMeshes';
    import { conductorMaterial, shownConductors } from '$lib/conductors';
    import { arrowCells, centroids, cornerCells, cornerValues } from '$lib/surfaceView';
    import { vectorColor } from '$lib/vectorColormaps';
    import { placedBodies, unionSolids } from '$lib/solids';
    import { outline as shapeOutline } from '$lib/shapes';
    import { ui } from '$lib/state/ui.svelte';

    /** The levels arrows by level span, dB below the top: the weakest shown are this far down. */
    const LEVEL_DB = 40;
    import { formatValue } from '$lib/units';
    import MathName from './MathName.svelte';
    import VectorLegend from './VectorLegend.svelte';
    import type { VectorColormapId } from '$lib/vectorColormaps';

    let {
        overlay,
        panel,
        iso = null,
        isolines: isolineCount = null,
        streams = null,
        grid,
        planes,
        surface = null,
        diverging,
        range: fixed = null,
        details,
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
        /** The project, whose objects are drawn with the field, in its length unit. */
        details: ProjectDetails;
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
        /** Isosurfaces of `values` over the whole volume, at `level` of the color range;
         * a signed range has one at each sign. */
        /** How many isolines each plane draws, inside the color scale; none when null. */
        isolines?: number | null;
        /** Field lines of `at`, the field at each node, at most `count`. */
        /** With `key`, what they are of (the run, the quantity, the phase), so a period
         * played again reuses them. */
        streams?: {
            at: (node: number) => [number, number, number];
            skip?: (node: number) => boolean;
            count: number;
            key?: string;
        } | null;
        iso?: {
            level: number;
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

    const scale = $derived(
        arrowScale && arrows
            ? { range: [0, arrowTop ?? 1], name: arrows.name, unit: arrows.unit }
            : { range, name: valueName, unit: valueUnit }
    );

    const box = $derived({
        min: AXES.map((a) => grid[a][0]) as [number, number, number],
        max: AXES.map((a) => grid[a][grid[a].length - 1]) as [number, number, number]
    });

    // Rebuilding the objects only when the box changes, not with each frame's grid.
    const boxKey = $derived(JSON.stringify(box));

    let renderer: THREE.WebGLRenderer | null = null;
    let camera: THREE.PerspectiveCamera | null = null;
    let controls: OrbitControls | null = null;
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

    // Field lines and isosurfaces take a few hundred milliseconds each over a large volume:
    // those of each phase are kept, so a period plays smoothly once it has played once.
    const CACHED = 400;
    const streamCache = new Map<string, THREE.BufferGeometry>();
    const isoCache = new Map<string, THREE.BufferGeometry[]>();
    function remember<T>(cache: Map<string, T>, key: string, value: T, drop?: (value: T) => void) {
        cache.set(key, value);
        for (const [old, kept] of cache) {
            if (cache.size <= CACHED) break;
            cache.delete(old);
            drop?.(kept);
        }
    }
    const dropGeometries = (geometries: THREE.BufferGeometry[]) =>
        geometries.forEach((geometry) => geometry.dispose());
    // Another grid makes them stale.
    $effect(() => {
        void grid;
        streamCache.forEach((geometry) => geometry.dispose());
        streamCache.clear();
        isoCache.forEach(dropGeometries);
        isoCache.clear();
    });

    /** The field lines, colored by strength on the sequential colors, the strongest full. */
    function buildStreams() {
        // A kept geometry stays for another frame; only one not kept goes.
        streamGroup.traverse((node) => {
            const line = node as THREE.LineSegments;
            if (!line.geometry?.userData.cached) line.geometry?.dispose();
            (line.material as THREE.Material | undefined)?.dispose();
        });
        streamGroup.clear();
        if (!streams) return;
        const sequential = ui.fieldColormap('sequential');
        const key = streams.key && `${streams.key}:${streams.count}:${sequential}:${dark}`;
        let geometry = key ? streamCache.get(key) : undefined;
        if (!geometry) {
            geometry = streamGeometry(
                streamlines({ ...grid, ...streams }, { count: streams.count }),
                sequential
            );
            geometry.userData.cached = !!key;
            if (key) remember(streamCache, key, geometry, (old) => old.dispose());
        }
        if (!geometry.getAttribute('position')) return;
        streamGroup.add(
            new THREE.LineSegments(geometry, new THREE.LineBasicMaterial({ vertexColors: true }))
        );
    }

    /** Field lines as segments colored by strength, the strongest hundredth at the top. */
    function streamGeometry(lines: Streamline[], sequential: ColormapId): THREE.BufferGeometry {
        const geometry = new THREE.BufferGeometry();
        if (!lines.length) return geometry;
        const top =
            mapRange(
                Float64Array.from(lines.flatMap(({ strengths }) => Array.from(strengths))),
                false
            )[1] || 1;
        const segments = lines.reduce(
            (n, { strengths }) => n + Math.max(0, strengths.length - 1),
            0
        );
        const positions = new Float32Array(6 * segments);
        const colors = new Float32Array(6 * segments);
        const color = new THREE.Color();
        let at = 0;
        for (const { points, strengths } of lines) {
            for (let i = 0; i + 1 < strengths.length; i++) {
                for (const end of [i, i + 1]) {
                    positions.set(points.subarray(3 * end, 3 * end + 3), at);
                    const [r, g, b] = colormapColor(
                        Math.min(strengths[end] / top, 1),
                        sequential,
                        dark
                    );
                    color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace);
                    colors[at] = color.r;
                    colors[at + 1] = color.g;
                    colors[at + 2] = color.b;
                    at += 3;
                }
            }
        }
        geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
        geometry.setAttribute('color', new THREE.BufferAttribute(colors, 3));
        return geometry;
    }

    function buildIso() {
        // Cached geometries stay for another frame; only uncached ones go.
        isoGroup.traverse((node) => {
            const mesh = node as THREE.Mesh;
            if (!mesh.geometry?.userData.cached) mesh.geometry?.dispose();
            (mesh.material as THREE.Material | undefined)?.dispose();
        });
        isoGroup.clear();
        if (!iso || !isoLevels.length) return;
        const [low, high] = range;
        const size = Math.max(...box.max.map((max, a) => max - box.min[a]));
        const key = iso.key && `${iso.key}:${isoLevels.join(',')}`;
        let geometries = key ? isoCache.get(key) : undefined;
        if (!geometries) {
            const values = iso.values();
            geometries = isoLevels.map((level) => {
                const points = isosurface({ ...grid, values, skip: iso.skip }, level);
                let geometry = new THREE.BufferGeometry();
                if (!points.length) return geometry;
                geometry.setAttribute('position', new THREE.BufferAttribute(points, 3));
                // Shared corners merged, so the surface shades smoothly.
                geometry = mergeVertices(geometry, 1e-6 * size);
                geometry.computeVertexNormals();
                geometry.userData.cached = !!key;
                return geometry;
            });
            if (key) remember(isoCache, key, geometries, dropGeometries);
        }
        for (const [k, level] of isoLevels.entries()) {
            const geometry = geometries[k];
            if (!geometry.getAttribute('position')) continue;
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
    scene.add(structure, fields);
    /** Until the camera is turned, panned or zoomed, it follows the view's size. */
    let placed = false;

    // Looking along an axis, as Fusion 360's view cube does, the view is orthographic, so
    // the faces show true to scale; turning it returns to perspective.
    let ortho: THREE.OrthographicCamera | null = null;
    /** The axis looked along, signed, while the view is orthographic. */
    let face = $state<{ axis: Axis3; sign: 1 | -1 } | null>(null);
    /** The direction from the target to the camera while looking along an axis. */
    let faceDirection = new THREE.Vector3();
    const viewing = () => (face ? ortho : camera);

    const render = () => {
        const shown = viewing();
        if (renderer && shown) renderer.render(scene, shown);
    };

    /** Looks along `axis` from its `sign` side, orthographically, the volume fitted. */
    function lookAlong(axis: Axis3, sign: 1 | -1) {
        if (!ortho || !controls || !camera) return;
        const center = new THREE.Vector3(...box.min.map((min, a) => (min + box.max[a]) / 2));
        const size = box.max.map((max, a) => max - box.min[a]);
        const a = AXES.indexOf(axis);
        // The extents across the view: z stays up, except looking along z, where y is.
        const [across, up] = a === 2 ? [size[0], size[1]] : [size[a === 0 ? 1 : 0], size[2]];
        const aspect = width / viewHeight || 1;
        const half = 0.55 * Math.max(up, across / aspect) || 10;
        Object.assign(ortho, {
            left: -half * aspect,
            right: half * aspect,
            top: half,
            bottom: -half,
            zoom: 1
        });
        const distance = 4 * Math.hypot(...size) || 100;
        ortho.near = distance / 1000;
        ortho.far = distance * 100;
        ortho.updateProjectionMatrix();
        faceDirection = new THREE.Vector3().setComponent(a, sign);
        // Straight down z the up axis would be the view's: a hair's tilt keeps y up on screen.
        if (a === 2) faceDirection.y = -1e-4 * sign;
        faceDirection.normalize();
        ortho.position.copy(center).addScaledVector(faceDirection, distance);
        face = { axis, sign };
        controls.object = ortho;
        controls.target.copy(center);
        controls.update();
        placed = true;
        render();
        readProbe();
    }

    /** Back to the perspective camera where the orthographic one stood, at the same scale. */
    function leaveFace() {
        if (!face || !ortho || !camera || !controls) return;
        const direction = ortho.position.clone().sub(controls.target).normalize();
        const half = ortho.top / ortho.zoom;
        const distance = half / Math.tan((camera.fov * Math.PI) / 180 / 2);
        camera.position.copy(controls.target).addScaledVector(direction, distance);
        camera.near = distance / 1000;
        camera.far = distance * 100;
        camera.updateProjectionMatrix();
        face = null;
        controls.object = camera;
        controls.update();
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
        if (!pointer || !camera) return;
        scene.updateMatrixWorld();
        raycaster.setFromCamera(pointer, viewing()!);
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
        const axes = labeledAxes(0.2 * Math.max(...size));
        axes.position.set(...box.min);
        structure.add(axes);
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
        for (const { material: fill, tree } of bodies) {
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
        // Sheets as flat polygons, wires as lines.
        if (extruded) return;
        for (const { node, pieces } of shownConductors(details)) {
            const material = details.materials.find((m) => m.id === conductorMaterial(node));
            const { r, g, b } = material?.rgba ?? { r: 160, g: 160, b: 160 };
            const color = new THREE.Color(`rgb(${r}, ${g}, ${b})`);
            for (const points of pieces) {
                const line = new THREE.BufferGeometry().setFromPoints(
                    points.map((p) => new THREE.Vector3(...p))
                );
                if (node.kind === 'wire') {
                    structure.add(new THREE.Line(line, new THREE.LineBasicMaterial({ color })));
                    continue;
                }
                structure.add(
                    new THREE.Mesh(
                        sheetGeometry(points),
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
                structure.add(
                    new THREE.LineLoop(
                        line,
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
        // The weakest would only clutter, more so through a volume.
        const weakest =
            (arrows.length === 'level' ? 10 ** (-LEVEL_DB / 20) : volume ? 0.08 : 0.03) * top;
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
            const level = Math.max(0, 1 + (20 * Math.log10(strength)) / LEVEL_DB);
            const length =
                full *
                (arrows.length === 'value' ? strength : arrows.length === 'level' ? level : 1);
            // Short arrows keep some width, so they still show, and their color.
            const width = Math.max(length, 0.4 * full);
            turn.setFromUnitVectors(yAxis, v.clone().normalize());
            matrix.compose(at, turn, new THREE.Vector3(width, length, width));
            mesh.setMatrixAt(i, matrix);
            if (volume) {
                const [r, g, b] = colormapColor(strength, sequential, dark);
                mesh.setColorAt(i, color.setRGB(r / 255, g / 255, b / 255, THREE.SRGBColorSpace));
            }
        });
        mesh.instanceMatrix.needsUpdate = true;
        if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
        arrowMesh = mesh;
        scene.add(mesh);
    }

    function fit() {
        if (!camera || !controls) return;
        if (face) {
            face = null;
            controls.object = camera;
        }
        const center = new THREE.Vector3(...box.min.map((min, a) => (min + box.max[a]) / 2));
        const radius = 0.5 * Math.hypot(...box.max.map((max, a) => max - box.min[a])) || 10;
        const fov = (camera.fov * Math.PI) / 180;
        const fitting = Math.min(fov, 2 * Math.atan(Math.tan(fov / 2) * camera.aspect));
        const distance = (radius / Math.sin(fitting / 2)) * 1.05;
        camera.position
            .copy(center)
            .addScaledVector(new THREE.Vector3(1, -1.6, 0.9).normalize(), distance);
        camera.near = distance / 1000;
        camera.far = distance * 100;
        camera.updateProjectionMatrix();
        controls.target.copy(center);
        controls.update();
        placed = false;
        render();
    }

    function resize() {
        if (!renderer || !camera || width <= 0) return;
        renderer.setSize(width, viewHeight);
        camera.aspect = width / viewHeight;
        camera.updateProjectionMatrix();
        if (ortho) {
            const half = ortho.top;
            ortho.left = -half * (width / viewHeight);
            ortho.right = half * (width / viewHeight);
            ortho.updateProjectionMatrix();
        }
        if (placed) render();
        else fit();
    }

    onMount(() => {
        renderer = new THREE.WebGLRenderer({ antialias: true });
        renderer.setPixelRatio(window.devicePixelRatio);
        host.appendChild(renderer.domElement);
        camera = new THREE.PerspectiveCamera(35, 1, 0.01, 1e6);
        camera.up.set(0, 0, 1);
        controls = new OrbitControls(camera, renderer.domElement);
        controls.addEventListener('start', () => (placed = true));
        ortho = new THREE.OrthographicCamera(-1, 1, 1, -1, 0.01, 1e6);
        ortho.up.set(0, 0, 1);
        controls.addEventListener('change', () => {
            // Turned away from the axis: perspective again. Zooming and panning keep it.
            if (face && ortho) {
                const direction = ortho.position.clone().sub(controls!.target).normalize();
                if (direction.dot(faceDirection) < 0.99999) leaveFace();
            }
            render();
            readProbe();
        });
        renderer.domElement.addEventListener('pointermove', movePointer);
        renderer.domElement.addEventListener('pointerleave', leavePointer);
        resize();
        return () => {
            controls?.dispose();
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
        void [details.geometry, details.materials, boxKey, dark];
        void [ui.structure.show, ui.structure.opacity];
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
    <!-- Views along each axis, orthographic, as Fusion 360's view cube; again for the far side. -->
    <div
        class={['absolute top-1.5 flex gap-1', panel ? 'right-[4.75rem]' : 'right-10']}
        role="group"
        aria-label="Views along an axis">
        {#each AXES as axis (axis)}
            {@const on = face?.axis === axis}
            <button
                type="button"
                class={[
                    'btn btn-ghost btn-sm bg-panel/80 h-7 min-w-7 px-1 text-xs tabular-nums',
                    on && 'text-accent'
                ]}
                aria-pressed={on}
                title={on
                    ? `Looking along ${face?.sign === 1 ? '−' : '+'}${axis}, orthographic; again for the other side, turn the view for perspective`
                    : `Look along −${axis}, from its + side, orthographic`}
                onclick={() => lookAlong(axis, on && face?.sign === 1 ? -1 : 1)}>
                {on && face?.sign === -1 ? '−' : ''}{axis.toUpperCase()}
            </button>
        {/each}
    </div>
    {#if panel}
        <ViewPanel>{@render panel()}</ViewPanel>
    {/if}
    {#if overlay}
        <div class="absolute inset-x-0 bottom-0">{@render overlay()}</div>
    {/if}
</div>
