<script lang="ts" module>
    import type { Axis3 } from '$lib/fieldSlice';

    export type FieldPlane = {
        normal: Axis3;
        /** The plane's grid index along its normal. */
        index: number;
        /** `[across, up]` values on it, as `planeAxes` orders them; null while they load. */
        values: ArrayLike<number> | null;
        /** Each node's material id, as `values`; null if the solver gave none. */
        regions: ArrayLike<number> | null;
    };
</script>

<script lang="ts">
    import { onMount, untrack } from 'svelte';
    import * as THREE from 'three';
    import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
    import Icon from '@iconify/svelte';
    import scan from '@iconify-icons/lucide/scan';
    import type { ProjectDetails } from '$lib/generated/editor/models';
    import { colormapGradient } from '$lib/colormaps';
    import { mapRange, rasterize } from '$lib/fieldMap';
    import { planeAxes, sectionMaterials, type PlaneSpan } from '$lib/fieldSlice';
    import { geometryOf, matrixOf } from '$lib/solidMeshes';
    import { placedSolids } from '$lib/solids';
    import { ui } from '$lib/state/ui.svelte';
    import { formatNumber } from '$lib/units';
    import MathName from './MathName.svelte';

    let {
        grid,
        planes,
        diverging,
        range: fixed = null,
        details,
        blank = null,
        lengthUnit,
        valueName,
        valueUnit,
        height = 480
    }: {
        /** The volume's node coordinates along x, y and z, in display units. */
        grid: Record<Axis3, ArrayLike<number>>;
        planes: FieldPlane[];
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
        height?: number;
    } = $props();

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

    const colormap = $derived(ui.fieldColormap(diverging ? 'diverging' : 'sequential'));
    const range = $derived.by<[number, number]>(() => {
        if (fixed) return fixed;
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
    scene.add(structure, fields);
    /** Until the camera is turned, panned or zoomed, it follows the view's size. */
    let placed = false;

    const render = () => renderer && camera && renderer.render(scene, camera);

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
        const axes = new THREE.AxesHelper(0.2 * Math.max(...size));
        axes.position.set(...box.min);
        structure.add(axes);
        if (!ui.structure.show) return;
        const edges = themeColor('--color-fg');
        for (const { object, solid, world } of placedSolids(details)) {
            const material = details.materials.find((m) => m.id === object.material);
            const { r, g, b } = material?.rgba ?? { r: 160, g: 160, b: 160 };
            const geometry = geometryOf(solid);
            const matrix = matrixOf(world);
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

    /** Each plane as a quad textured with its values, at its place in the volume. */
    function buildFields() {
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
                        alphaTest: 0.5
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
                plane.regions ? (quad.materials?.ids ?? null) : null
            );
            quad.context.putImageData(new ImageData(pixels, w, h), 0, 0);
            quad.texture.needsUpdate = true;
        }
        for (const normal of AXES) if (!shown.has(normal)) removeQuad(normal);
        render();
    }

    function fit() {
        if (!camera || !controls) return;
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
        renderer.setSize(width, height);
        camera.aspect = width / height;
        camera.updateProjectionMatrix();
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
        controls.addEventListener('change', render);
        resize();
        return () => {
            controls?.dispose();
            dispose(structure);
            dispose(fields);
            renderer?.dispose();
            renderer?.domElement.remove();
            renderer = null;
        };
    });

    $effect(() => {
        void [width, height];
        untrack(resize);
    });

    $effect(() => {
        void [details.geometry, details.groups, details.materials, boxKey, dark];
        void [ui.structure.show, ui.structure.opacity];
        untrack(() => {
            buildStructure();
            render();
        });
    });

    $effect(() => {
        void [planes, range, colormap, dark, ui.fieldSmooth, grid, blank];
        untrack(buildFields);
    });
</script>

<div class="grid gap-1">
    <div class="flex gap-3">
        <div
            class="bg-inset relative min-w-0 flex-1 overflow-hidden rounded select-none"
            style:height="{height}px"
            bind:clientWidth={width}>
            <div bind:this={host} class="absolute inset-0" role="presentation"></div>
            <span class="text-faint pointer-events-none absolute bottom-2 left-2 text-[10px]">
                x red · y green · z blue · {lengthUnit} · drag turns, right-drag pans, wheel zooms
            </span>
            <button
                type="button"
                class="btn btn-ghost btn-sm bg-panel/80 absolute top-1.5 right-1.5 size-7 px-0"
                title="Fit the volume in the view"
                aria-label="Fit the view"
                onclick={fit}>
                <Icon icon={scan} class="size-3.5" />
            </button>
        </div>
        <div class="text-muted flex flex-col justify-between text-[11px] tabular-nums">
            <span>{formatNumber(range[1])}</span>
            <div
                class="w-3 flex-1 rounded-sm"
                role="img"
                aria-label="Color scale of {valueName}"
                style:background={colormapGradient(colormap, dark)}>
            </div>
            <span>{formatNumber(range[0])}</span>
        </div>
    </div>
    <p class="text-muted text-xs tabular-nums">
        <MathName name={valueName} /> from {formatNumber(range[0])} to {formatNumber(range[1])}
        {valueUnit}
    </p>
</div>
