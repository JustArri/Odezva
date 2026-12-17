<script lang="ts">
    import { onMount, untrack } from 'svelte';
    import * as THREE from 'three';
    import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
    import { colormapColor, type ColormapId } from '$lib/colormaps';

    /**
     * A 3D pattern as CST draws it: a surface whose radius in each direction is the value
     * there between `bottom` (the center) and `top`, colored alike, with the axes through it.
     */
    let {
        theta,
        phi,
        values,
        bottom,
        top,
        colormap,
        dark
    }: {
        theta: Float64Array;
        phi: Float64Array;
        /** θ-major, in the view's scale. */
        values: Float64Array;
        bottom: number;
        top: number;
        colormap: ColormapId;
        dark: boolean;
    } = $props();

    let host: HTMLDivElement;
    let width = $state(400);
    const height = 360;
    let renderer: THREE.WebGLRenderer | null = null;
    let camera: THREE.PerspectiveCamera | null = null;
    let controls: OrbitControls | null = null;
    const scene = new THREE.Scene();
    let pattern: THREE.Object3D | null = null;
    scene.add(new THREE.HemisphereLight(0xffffff, 0x888899, 2.4));

    const render = () => renderer && camera && renderer.render(scene, camera);

    function axes(): THREE.Group {
        const group = new THREE.Group();
        const colors = [0xd0453a, 0x3a9d4a, 0x3a6bd0];
        for (let axis = 0; axis < 3; axis++) {
            const end = new THREE.Vector3();
            end.setComponent(axis, 1.35);
            const line = new THREE.Line(
                new THREE.BufferGeometry().setFromPoints([new THREE.Vector3(), end]),
                new THREE.LineBasicMaterial({ color: colors[axis] })
            );
            group.add(line);
            const canvas = document.createElement('canvas');
            canvas.width = canvas.height = 64;
            const context = canvas.getContext('2d')!;
            context.fillStyle = `#${colors[axis].toString(16).padStart(6, '0')}`;
            context.font = 'bold 44px sans-serif';
            context.textAlign = 'center';
            context.textBaseline = 'middle';
            context.fillText('xyz'[axis], 32, 34);
            const label = new THREE.Sprite(
                new THREE.SpriteMaterial({ map: new THREE.CanvasTexture(canvas) })
            );
            label.position.copy(end).multiplyScalar(1.1);
            label.scale.setScalar(0.16);
            group.add(label);
        }
        return group;
    }

    function surface(): THREE.Mesh {
        const rows = theta.length;
        const columns = phi.length;
        // The φ seam repeats the first column so the surface closes.
        const positions = new Float32Array(rows * (columns + 1) * 3);
        const colors = new Float32Array(rows * (columns + 1) * 3);
        const span = top - bottom || 1;
        for (let i = 0; i < rows; i++) {
            const [st, ct] = [Math.sin(theta[i]), Math.cos(theta[i])];
            for (let j = 0; j <= columns; j++) {
                const column = j % columns;
                const value = values[i * columns + column];
                const share = Number.isFinite(value)
                    ? Math.min(Math.max((value - bottom) / span, 0), 1)
                    : 0;
                const [sp, cp] = [Math.sin(phi[column]), Math.cos(phi[column])];
                const k = 3 * (i * (columns + 1) + j);
                positions.set([share * st * cp, share * st * sp, share * ct], k);
                const [r, g, b] = colormapColor(share, colormap, dark);
                colors.set([r / 255, g / 255, b / 255], k);
            }
        }
        const indices: number[] = [];
        for (let i = 0; i + 1 < rows; i++) {
            for (let j = 0; j < columns; j++) {
                const a = i * (columns + 1) + j;
                const b = a + columns + 1;
                indices.push(a, b, a + 1, a + 1, b, b + 1);
            }
        }
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3));
        geometry.setAttribute('color', new THREE.BufferAttribute(colors, 3));
        geometry.setIndex(indices);
        geometry.computeVertexNormals();
        return new THREE.Mesh(
            geometry,
            new THREE.MeshLambertMaterial({ vertexColors: true, side: THREE.DoubleSide })
        );
    }

    function dispose(object: THREE.Object3D) {
        object.traverse((child) => {
            const drawn = child as THREE.Mesh;
            drawn.geometry?.dispose();
            const material = drawn.material as THREE.Material | undefined;
            material?.dispose();
        });
    }

    function build() {
        if (pattern) {
            scene.remove(pattern);
            dispose(pattern);
        }
        pattern = new THREE.Group().add(surface(), axes());
        scene.add(pattern);
        render();
    }

    onMount(() => {
        renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
        renderer.setPixelRatio(window.devicePixelRatio);
        host.appendChild(renderer.domElement);
        camera = new THREE.PerspectiveCamera(35, 1, 0.01, 100);
        camera.up.set(0, 0, 1);
        camera.position.set(2.6, -3.4, 2.2);
        controls = new OrbitControls(camera, renderer.domElement);
        controls.addEventListener('change', render);
        resize();
        build();
        return () => {
            controls?.dispose();
            if (pattern) dispose(pattern);
            renderer?.dispose();
            renderer?.domElement.remove();
            renderer = null;
        };
    });

    function resize() {
        if (!renderer || !camera || width <= 0) return;
        renderer.setSize(width, height);
        camera.aspect = width / height;
        camera.updateProjectionMatrix();
        render();
    }

    $effect(() => {
        void width;
        untrack(resize);
    });

    $effect(() => {
        void [theta, phi, values, bottom, top, colormap, dark];
        untrack(build);
    });
</script>

<div
    bind:this={host}
    bind:clientWidth={width}
    class="w-full overflow-hidden rounded border border-(--c-border)"
    style:height="{height}px"
    role="img"
    aria-label="3D pattern; drag to turn it">
</div>
