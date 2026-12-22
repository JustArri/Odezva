import * as THREE from 'three';
import { colormapTable, TABLE_SIZE, type ColormapId } from '$lib/colormaps';

/** Samples of each axis' lookup from a share of the box to a share of its nodes. */
const LOOKUP = 2048;
/** Steps along the longest ray through the box. */
const STEPS = 384;

const vertexShader = /* glsl */ `
    varying vec3 world;
    void main() {
        vec4 at = modelMatrix * vec4(position, 1.0);
        world = at.xyz;
        gl_Position = projectionMatrix * viewMatrix * at;
    }
`;

/** How much of the light the fog gives off it also takes from what lies behind it. */
const ABSORB = 0.45;

const fragmentShader = /* glsl */ `
    #define ABSORB ${ABSORB.toFixed(2)}
    precision highp float;
    precision highp sampler3D;
    uniform sampler3D volume;
    uniform sampler2D lookup;
    uniform sampler2D colors;
    uniform vec3 boxMin;
    uniform vec3 boxMax;
    uniform float density;
    uniform float threshold;
    uniform bool signedValues;
    uniform bool ortho;
    uniform vec3 forward;
    varying vec3 world;

    // Where the box's share p lies in the texture, through each axis' nodes.
    vec3 texel(vec3 p) {
        // The volume's texture runs z, y, x: z inner.
        return vec3(
            texture2D(lookup, vec2(p.z, 5.0 / 6.0)).r,
            texture2D(lookup, vec2(p.y, 0.5)).r,
            texture2D(lookup, vec2(p.x, 1.0 / 6.0)).r
        );
    }

    void main() {
        vec3 direction = ortho ? normalize(forward) : normalize(world - cameraPosition);
        vec3 origin = ortho ? world - direction * 4.0 * distance(boxMin, boxMax) : cameraPosition;
        // Where the ray enters and leaves the box.
        vec3 inverse = 1.0 / direction;
        vec3 a = (boxMin - origin) * inverse;
        vec3 b = (boxMax - origin) * inverse;
        vec3 near = min(a, b);
        vec3 far = max(a, b);
        float enter = max(max(max(near.x, near.y), near.z), 0.0);
        float leave = min(min(far.x, far.y), far.z);
        if (leave <= enter) discard;
        vec3 size = boxMax - boxMin;
        float diagonal = length(size);
        float step = diagonal / float(${STEPS});
        // A jittered start, so steps leave no bands.
        float jitter = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
        vec3 color = vec3(0.0);
        float alpha = 0.0;
        for (int i = 0; i < ${STEPS}; i++) {
            float t = enter + (float(i) + jitter) * step;
            if (t > leave || alpha > 0.97) break;
            vec3 p = (origin + t * direction - boxMin) / size;
            vec2 node = texture(volume, texel(p)).rg;
            // Mostly in a conductor: the ray ends.
            if (node.g > 0.5) break;
            float shade = node.r;
            float strength = signedValues ? abs(2.0 * shade - 1.0) : shade;
            // Clear under the threshold, then denser toward the top.
            float ramp = clamp((strength - threshold) / (1.0 - threshold), 0.0, 1.0);
            if (ramp <= 0.0) continue;
            float opacity = 1.0 - exp(-density * ramp * sqrt(ramp) * step / diagonal);
            vec3 c = texture2D(colors, vec2(shade, 0.5)).rgb;
            // It glows more than it hides what is behind it, so a strong core shows
            // through the weaker fog around it.
            color += (1.0 - alpha) * opacity * c;
            alpha += (1.0 - alpha) * opacity * ABSORB;
        }
        if (alpha < 0.002 && max(max(color.r, color.g), color.b) < 0.002) discard;
        // Premultiplied: the glow adds to what is behind, dimmed only by what the fog absorbs.
        gl_FragColor = vec4(color, alpha);
        #include <colorspace_fragment>
    }
`;

export type FogGrid = Record<'x' | 'y' | 'z', ArrayLike<number>>;

/**
 * A field as a glowing fog through its volume, thin where it is weak and dense where it is
 * strong, colored as the color scale: rays through the box step through a 3D texture of the
 * values, through lookups that place the rectilinear grid's nodes. A ray ends in a conductor.
 */
export class VolumeFog {
    readonly mesh: THREE.Mesh<THREE.BoxGeometry, THREE.ShaderMaterial>;
    private texture: THREE.Data3DTexture | null = null;
    private lookup: THREE.DataTexture | null = null;
    private colors: THREE.DataTexture | null = null;
    private grid: FogGrid | null = null;

    constructor() {
        const material = new THREE.ShaderMaterial({
            vertexShader,
            fragmentShader,
            uniforms: {
                volume: { value: null },
                lookup: { value: null },
                colors: { value: null },
                boxMin: { value: new THREE.Vector3() },
                boxMax: { value: new THREE.Vector3() },
                density: { value: 1 },
                threshold: { value: 0.25 },
                signedValues: { value: false },
                ortho: { value: false },
                forward: { value: new THREE.Vector3() }
            },
            transparent: true,
            premultipliedAlpha: true,
            blending: THREE.CustomBlending,
            blendSrc: THREE.OneFactor,
            blendDst: THREE.OneMinusSrcAlphaFactor,
            depthWrite: false,
            depthTest: false,
            side: THREE.BackSide
        });
        this.mesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), material);
        // Drawn over what is opaque, inside the box from any side.
        this.mesh.renderOrder = 10;
        this.mesh.frustumCulled = false;
        this.mesh.onBeforeRender = (_renderer, _scene, camera) => {
            const uniforms = this.mesh.material.uniforms;
            uniforms.ortho.value = camera instanceof THREE.OrthographicCamera;
            camera.getWorldDirection(uniforms.forward.value);
        };
    }

    dispose() {
        this.texture?.dispose();
        this.lookup?.dispose();
        this.colors?.dispose();
        this.mesh.geometry.dispose();
        this.mesh.material.dispose();
    }

    /** Shows `values` at the nodes of `grid`, over `range` of the colors; nodes `skip`
     * passes stop the rays. */
    update(
        grid: FogGrid,
        values: ArrayLike<number>,
        range: [number, number],
        signed: boolean,
        skip: ((node: number) => boolean) | undefined,
        colormap: ColormapId,
        dark: boolean
    ) {
        const [nx, ny, nz] = [grid.x.length, grid.y.length, grid.z.length];
        if (nx < 2 || ny < 2 || nz < 2) {
            this.mesh.visible = false;
            return;
        }
        this.mesh.visible = true;
        if (grid !== this.grid) this.place(grid);
        const [low, high] = range;
        const span = high - low || 1;
        // Each node's share of the color range, and whether it is in a conductor.
        const data = new Uint8Array(2 * nx * ny * nz);
        // The neutral middle of a signed range, or the bottom, is clear.
        const clear = signed ? 128 : 0;
        for (let node = 0; node < nx * ny * nz; node++) {
            const value = values[node];
            if (skip?.(node)) {
                data[2 * node] = clear;
                data[2 * node + 1] = 255;
            } else
                data[2 * node] = Number.isFinite(value)
                    ? Math.round(255 * Math.min(1, Math.max(0, (value - low) / span)))
                    : clear;
        }
        if (!this.texture || this.texture.image.data?.length !== data.length) {
            this.texture?.dispose();
            this.texture = new THREE.Data3DTexture(data, nz, ny, nx);
            this.texture.format = THREE.RGFormat;
            this.texture.minFilter = this.texture.magFilter = THREE.LinearFilter;
            this.texture.unpackAlignment = 1;
        } else this.texture.image.data = data;
        this.texture.needsUpdate = true;

        const table = colormapTable(colormap, dark);
        const rgba = new Uint8Array(4 * TABLE_SIZE);
        for (let i = 0; i < TABLE_SIZE; i++) {
            rgba.set(table.subarray(3 * i, 3 * i + 3), 4 * i);
            rgba[4 * i + 3] = 255;
        }
        this.colors?.dispose();
        this.colors = new THREE.DataTexture(rgba, TABLE_SIZE, 1);
        this.colors.colorSpace = THREE.SRGBColorSpace;
        this.colors.magFilter = this.colors.minFilter = THREE.LinearFilter;
        this.colors.needsUpdate = true;

        const uniforms = this.mesh.material.uniforms;
        uniforms.volume.value = this.texture;
        uniforms.colors.value = this.colors;
        uniforms.signedValues.value = signed;
    }

    /** How the fog looks: clear under `from` of the color range (of its distance from
     * zero for a signed value), then thickening as the share above it to the power 1.5, so
     * that at the top light fades by e over 1/density of the box's diagonal. */
    look(density: number, from: number) {
        const uniforms = this.mesh.material.uniforms;
        uniforms.density.value = density;
        uniforms.threshold.value = Math.min(0.95, Math.max(0, from));
    }

    /** The box and the lookups for another grid. */
    private place(grid: FogGrid) {
        this.grid = grid;
        const axes = [grid.x, grid.y, grid.z];
        const min = axes.map((a) => a[0]);
        const max = axes.map((a) => a[a.length - 1]);
        const uniforms = this.mesh.material.uniforms;
        uniforms.boxMin.value.set(min[0], min[1], min[2]);
        uniforms.boxMax.value.set(max[0], max[1], max[2]);
        this.mesh.scale.set(max[0] - min[0], max[1] - min[1], max[2] - min[2]);
        this.mesh.position.set((min[0] + max[0]) / 2, (min[1] + max[1]) / 2, (min[2] + max[2]) / 2);
        // Rows x, y and z: each the texture coordinate of the node at a share of the box.
        const table = new Float32Array(3 * LOOKUP);
        axes.forEach((axis, row) => {
            const n = axis.length;
            let node = 0;
            for (let s = 0; s < LOOKUP; s++) {
                const at = min[row] + ((s + 0.5) / LOOKUP) * (max[row] - min[row]);
                while (node + 2 < n && axis[node + 1] <= at) node++;
                const f = (at - axis[node]) / (axis[node + 1] - axis[node] || 1);
                table[row * LOOKUP + s] = (node + Math.min(1, Math.max(0, f)) + 0.5) / n;
            }
        });
        this.lookup?.dispose();
        this.lookup = new THREE.DataTexture(table, LOOKUP, 3, THREE.RedFormat, THREE.FloatType);
        this.lookup.minFilter = this.lookup.magFilter = THREE.NearestFilter;
        this.lookup.needsUpdate = true;
        uniforms.lookup.value = this.lookup;
    }
}
