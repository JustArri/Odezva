import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';

const FOV = 35;
const TAN_HALF = Math.tan((FOV * Math.PI) / 360);

export type Box3 = { min: ArrayLike<number>; max: ArrayLike<number> };

/** A camera as the views place it, to keep while a view is away. */
export type SavedView = {
    position: number[];
    target: number[];
    orthographic?: boolean;
    half?: number;
};

/**
 * The 3D views' camera: z up, turned by dragging, panned by right-dragging, and zoomed by the
 * wheel toward the point under the pointer. It is perspective or orthographic; switching
 * keeps what shows at the target, and the view cube turns it to look along a direction.
 */
export class ViewCamera {
    readonly perspective = new THREE.PerspectiveCamera(FOV, 1, 0.01, 1e6);
    readonly parallel = new THREE.OrthographicCamera(-1, 1, 1, -1, -1e6, 1e6);
    readonly controls: OrbitControls;
    camera: THREE.PerspectiveCamera | THREE.OrthographicCamera;
    private aspect = 1;
    private turning = 0;

    constructor(element: HTMLElement, orthographic = false) {
        this.perspective.up.set(0, 0, 1);
        this.parallel.up.set(0, 0, 1);
        this.camera = orthographic ? this.parallel : this.perspective;
        this.controls = new OrbitControls(this.camera, element);
        this.controls.zoomToCursor = true;
    }

    get orthographic(): boolean {
        return this.camera === this.parallel;
    }

    dispose() {
        this.turning++;
        this.controls.dispose();
    }

    /** World to view rotation, column-major, for the view cube. */
    turn(): number[] {
        this.camera.updateMatrixWorld();
        return this.camera.matrixWorldInverse.clone().setPosition(0, 0, 0).elements;
    }

    resize(width: number, height: number) {
        this.aspect = width > 0 && height > 0 ? width / height : 1;
        this.perspective.aspect = this.aspect;
        this.perspective.updateProjectionMatrix();
        this.parallel.left = this.parallel.bottom * this.aspect;
        this.parallel.right = this.parallel.top * this.aspect;
        this.parallel.updateProjectionMatrix();
    }

    /** Frames `box` from the front, a little from the right and above. */
    fit(box: Box3) {
        const center = new THREE.Vector3(...[0, 1, 2].map((i) => (box.min[i] + box.max[i]) / 2));
        const radius = 0.5 * Math.hypot(...[0, 1, 2].map((i) => box.max[i] - box.min[i])) || 10;
        const fov = (FOV * Math.PI) / 180;
        const fitting = Math.min(fov, 2 * Math.atan(TAN_HALF * this.aspect));
        const distance = (radius / Math.sin(fitting / 2)) * 1.05;
        const direction = new THREE.Vector3(1, -1.6, 0.9).normalize();
        this.turning++;
        this.camera.position.copy(center).addScaledVector(direction, distance);
        this.place(distance, radius * 1.05 * Math.max(1, 1 / this.aspect));
        this.controls.target.copy(center);
        this.controls.update();
    }

    /** Places the camera as `saved` keeps it. */
    restore(saved: SavedView) {
        this.camera = saved.orthographic ? this.parallel : this.perspective;
        this.controls.object = this.camera;
        this.camera.position.fromArray(saved.position);
        this.controls.target.fromArray(saved.target);
        const distance = this.camera.position.distanceTo(this.controls.target);
        this.place(distance, saved.half ?? distance * TAN_HALF);
        this.controls.update();
    }

    save(): SavedView {
        return {
            position: this.camera.position.toArray(),
            target: this.controls.target.toArray(),
            orthographic: this.orthographic,
            half: this.shownHalf()
        };
    }

    /** Sets both cameras' depth range for `distance` from the target, and the orthographic
     * one's `half` height. */
    private place(distance: number, half: number) {
        const { perspective, parallel } = this;
        perspective.near = distance / 1000;
        perspective.far = distance * 100;
        parallel.near = -distance * 100;
        parallel.far = distance * 100;
        parallel.top = half;
        parallel.bottom = -half;
        parallel.left = -half * this.aspect;
        parallel.right = half * this.aspect;
        parallel.zoom = 1;
        perspective.updateProjectionMatrix();
        parallel.updateProjectionMatrix();
    }

    /** Half the height the view shows at the target. */
    shownHalf(): number {
        const camera = this.camera;
        if (camera instanceof THREE.OrthographicCamera) return camera.top / camera.zoom;
        return camera.position.distanceTo(this.controls.target) * TAN_HALF;
    }

    /** Switches between perspective and orthographic projection, keeping what the view
     * shows at the target. */
    project(orthographic: boolean) {
        const target = this.controls.target;
        const half = this.shownHalf();
        const direction = this.camera.position.clone().sub(target).normalize();
        const next = orthographic ? this.parallel : this.perspective;
        const distance = half / TAN_HALF;
        next.position.copy(target).addScaledVector(direction, distance);
        this.camera = next;
        this.place(distance, half);
        this.controls.object = next;
        this.controls.update();
    }

    /** Turns the view to look along `-direction` at the target, keeping its distance and
     * size, over a quarter of a second. */
    look(direction: THREE.Vector3) {
        const target = this.controls.target.clone();
        const distance = this.camera.position.distanceTo(target);
        const from = this.camera.position.clone().sub(target).normalize();
        // Straight down or up, the front stays below.
        const to = direction.clone().normalize();
        if (Math.abs(to.z) > 0.9999) to.set(0, -1e-4, Math.sign(to.z)).normalize();
        const start = performance.now();
        const id = ++this.turning;
        const frame = (now: number) => {
            if (id !== this.turning) return;
            const t = Math.min(1, (now - start) / 250);
            const ease = t * (2 - t);
            const along = from.clone().lerp(to, ease);
            if (along.lengthSq() < 1e-8) along.copy(to);
            this.camera.position.copy(target).addScaledVector(along.normalize(), distance);
            this.controls.update();
            if (t < 1) requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
    }

    /** Turns the view about the target by a drag of `dx` and `dy` pixels, as dragging the
     * view does: about z, and up or down short of the poles. */
    orbit(dx: number, dy: number) {
        this.turning++;
        const target = this.controls.target;
        const offset = this.camera.position.clone().sub(target);
        const spherical = new THREE.Spherical().setFromCartesianCoords(
            offset.x,
            offset.z,
            -offset.y
        );
        // Three's spherical coordinates take y as the pole: here z.
        spherical.theta -= 0.01 * dx;
        spherical.phi = Math.min(Math.PI - 1e-4, Math.max(1e-4, spherical.phi - 0.01 * dy));
        const turned = new THREE.Vector3().setFromSpherical(spherical);
        this.camera.position.set(target.x + turned.x, target.y - turned.z, target.z + turned.y);
        this.controls.update();
    }

    /** Moves the target to `center`, keeping how far and from where it is seen. */
    center(center: THREE.Vector3) {
        this.camera.position.add(center.clone().sub(this.controls.target));
        this.controls.target.copy(center);
        this.controls.update();
    }
}
