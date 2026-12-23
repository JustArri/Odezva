// Lumped elements and discrete sources as small parts in 3D: what each
// device is, at the edge the solver puts it on, along its path's direction.
import * as THREE from 'three';
import type { CircuitExprInfo, ExprInfo } from '$lib/generated/editor/models';
import { constant } from '$lib/geometry';

/** Whether an angle of 0° or 180° is 180°: pointing from `end` to `position`. */
export const reversed = (angle: ExprInfo | null | undefined) =>
    angle != null && Math.abs((constant(angle.value) ?? 0) - 180) < 1;

/** What a device is, for its symbol. `reverse`: it points from `end` to `position`. */
export type SymbolKind =
    | { type: 'rlc'; parts: ('r' | 'l' | 'c')[]; parallel: boolean }
    | { type: 'diode'; reverse: boolean }
    | { type: 'block' }
    | { type: 'voltage'; reverse: boolean }
    | { type: 'current'; reverse: boolean }
    | { type: 'port'; reverse: boolean };

const COLORS = {
    lead: 0x9aa3ad,
    resistor: 0xd8c39a,
    band: 0x7a4b2a,
    inductor: 0xc8793a,
    capacitor: 0x8ea6c0,
    diode: 0x2b2b2e,
    cathode: 0xd5d8dc,
    block: 0x4b5563,
    voltage: 0xd9534f,
    current: 0x3d8fd6,
    port: 0xe8743b
};

/** An element's circuit as a symbol. */
export function circuitSymbol(circuit: CircuitExprInfo): SymbolKind {
    if (circuit.type === 'rlc') {
        const parts = (['r', 'l', 'c'] as const).filter(
            (part) =>
                circuit[({ r: 'resistance', l: 'inductance', c: 'capacitance' } as const)[part]] !=
                null
        );
        return {
            type: 'rlc',
            parts: parts.length ? [...parts] : ['r'],
            parallel: circuit.topology === 'parallel'
        };
    }
    if (circuit.type === 'diode') {
        return { type: 'diode', reverse: reversed(circuit.angle) };
    }
    return { type: 'block' };
}

/**
 * Where a path from `start` along x, then y, then z to `end` puts its
 * device: the path's points, its middle, and the direction and room of the
 * straight run holding the middle.
 */
export function devicePlace(start: THREE.Vector3, end: THREE.Vector3) {
    const points = [
        start,
        new THREE.Vector3(end.x, start.y, start.z),
        new THREE.Vector3(end.x, end.y, start.z),
        end
    ].filter((point, k, all) => k === 0 || point.distanceTo(all[k - 1]) > 0);
    const lengths = points.slice(1).map((point, k) => point.distanceTo(points[k]));
    const total = lengths.reduce((a, b) => a + b, 0);
    let rest = total / 2;
    for (let k = 0; k < lengths.length; k++) {
        if (rest <= lengths[k] + 1e-12) {
            const direction = points[k + 1].clone().sub(points[k]).normalize();
            const middle = points[k].clone().addScaledVector(direction, rest);
            const room = 2 * Math.min(rest, lengths[k] - rest);
            return { points, middle, direction, total, room };
        }
        rest -= lengths[k];
    }
    return { points, middle: start.clone(), direction: new THREE.Vector3(0, 0, 1), total, room: 0 };
}

const material = (color: number) =>
    new THREE.MeshStandardMaterial({ color, roughness: 0.55, metalness: 0.1 });

/** A cylinder along y from `from` to `to`, of radius `r`. */
function rod(r: number, from: number, to: number, color: number, segments = 16) {
    const mesh = new THREE.Mesh(
        new THREE.CylinderGeometry(r, r, Math.max(to - from, 1e-9), segments),
        material(color)
    );
    mesh.position.y = (from + to) / 2;
    return mesh;
}

/** A coil along y from `from` to `to`, of radius `r`, its wire `wire` thick. */
function coil(r: number, from: number, to: number, wire: number, color: number) {
    const turns = 5;
    const steps = turns * 24;
    const curve = new THREE.CatmullRomCurve3(
        Array.from({ length: steps + 1 }, (_, k) => {
            const a = (2 * Math.PI * turns * k) / steps;
            return new THREE.Vector3(
                r * Math.cos(a),
                from + ((to - from) * k) / steps,
                r * Math.sin(a)
            );
        })
    );
    return new THREE.Mesh(new THREE.TubeGeometry(curve, steps, wire, 8, false), material(color));
}

/** One part, along y from −h to h, of radius `r`. */
function part(kind: 'r' | 'l' | 'c', h: number, r: number): THREE.Group {
    const group = new THREE.Group();
    const lead = r * 0.14;
    if (kind === 'r') {
        group.add(rod(lead, -h, h, COLORS.lead, 8));
        group.add(rod(r, -0.7 * h, 0.7 * h, COLORS.resistor));
        for (const at of [-0.4, -0.1, 0.2]) {
            group.add(rod(r * 1.04, at * h, (at + 0.12) * h, COLORS.band));
        }
    } else if (kind === 'l') {
        group.add(rod(lead, -h, -0.75 * h, COLORS.lead, 8));
        group.add(rod(lead, 0.75 * h, h, COLORS.lead, 8));
        group.add(coil(r * 0.85, -0.75 * h, 0.75 * h, r * 0.18, COLORS.inductor));
    } else {
        const gap = 0.12 * h;
        group.add(rod(lead, -h, -gap, COLORS.lead, 8));
        group.add(rod(lead, gap, h, COLORS.lead, 8));
        group.add(rod(r * 1.4, -gap - 0.1 * h, -gap, COLORS.capacitor, 24));
        group.add(rod(r * 1.4, gap, gap + 0.1 * h, COLORS.capacitor, 24));
    }
    return group;
}

/** A cone along y with its tip at `tip`, pointing up (or down with `down`). */
function cone(r: number, length: number, tip: number, color: number, down = false) {
    const mesh = new THREE.Mesh(new THREE.ConeGeometry(r, length, 20), material(color));
    mesh.position.y = tip - (down ? -1 : 1) * (length / 2);
    if (down) mesh.rotation.z = Math.PI;
    return mesh;
}

/** The symbol along y, centered, `length` long and `r` thick. */
function shape(kind: SymbolKind, length: number, r: number): THREE.Group {
    const h = length / 2;
    const group = new THREE.Group();
    const lead = r * 0.14;
    switch (kind.type) {
        case 'rlc': {
            const n = kind.parts.length;
            if (!kind.parallel || n === 1) {
                kind.parts.forEach((each, k) => {
                    const one = part(each, h / n, r);
                    one.position.y = -h + (2 * k + 1) * (h / n);
                    group.add(one);
                });
            } else {
                // Side by side, joined at both ends.
                const pitch = r * 2.8;
                const inner = h * 0.8;
                kind.parts.forEach((each, k) => {
                    const one = part(each, inner, r);
                    one.position.x = (k - (n - 1) / 2) * pitch;
                    group.add(one);
                });
                for (const y of [-inner, inner]) {
                    const rung = rod(
                        lead,
                        -((n - 1) / 2) * pitch,
                        ((n - 1) / 2) * pitch,
                        COLORS.lead,
                        8
                    );
                    rung.rotation.z = Math.PI / 2;
                    rung.position.set(0, y, 0);
                    group.add(rung);
                }
                group.add(rod(lead, -h, -inner, COLORS.lead, 8));
                group.add(rod(lead, inner, h, COLORS.lead, 8));
            }
            break;
        }
        case 'diode': {
            // Current flows toward the band: the cathode.
            const s = kind.reverse ? -1 : 1;
            group.add(rod(lead, -h, h, COLORS.lead, 8));
            group.add(rod(r, -0.6 * h, 0.6 * h, COLORS.diode));
            const band = rod(r * 1.04, 0.32 * h, 0.48 * h, COLORS.cathode);
            band.position.y *= s;
            group.add(band);
            break;
        }
        case 'block': {
            group.add(rod(lead, -h, h, COLORS.lead, 8));
            const box = new THREE.Mesh(
                new THREE.BoxGeometry(r * 2.2, 1.2 * h, r * 2.2),
                material(COLORS.block)
            );
            group.add(box);
            break;
        }
        case 'voltage':
        case 'current': {
            const color = kind.type === 'voltage' ? COLORS.voltage : COLORS.current;
            const s = kind.reverse ? -1 : 1;
            const ball = Math.min(r * 1.7, 0.45 * h);
            group.add(rod(lead, -h, h, COLORS.lead, 8));
            group.add(new THREE.Mesh(new THREE.SphereGeometry(ball, 24, 16), material(color)));
            if (kind.type === 'voltage') {
                // A plus on the end it drives toward.
                const arm = ball * 0.7;
                const thick = ball * 0.16;
                const at = s * (ball + arm * 0.9);
                const across = new THREE.Mesh(
                    new THREE.BoxGeometry(arm * 1.6, thick, thick),
                    material(color)
                );
                across.position.y = at;
                const along = new THREE.Mesh(
                    new THREE.BoxGeometry(thick, arm * 1.6, thick),
                    material(color)
                );
                along.position.y = at;
                const deep = new THREE.Mesh(
                    new THREE.BoxGeometry(thick, thick, arm * 1.6),
                    material(color)
                );
                deep.position.y = at;
                group.add(across, along, deep);
            } else {
                group.add(cone(ball * 0.45, ball * 0.9, s * (ball + ball * 0.95), color, s < 0));
            }
            break;
        }
        case 'port': {
            // A body for its impedance and an arrow the way it drives.
            const s = kind.reverse ? -1 : 1;
            group.add(rod(lead, -h, h, COLORS.lead, 8));
            group.add(rod(r, -0.55 * h, 0.15 * h, COLORS.port));
            group.add(cone(r * 1.5, 0.45 * h, 0.75 * h, COLORS.port));
            if (s < 0) group.rotation.z = Math.PI;
            break;
        }
    }
    return group;
}

/**
 * A device's symbol at the middle of its path from `start` to `end`,
 * along the run that holds it: as long as half the path where the run
 * has room, its thickness in proportion.
 */
export function loadSymbol(
    kind: SymbolKind,
    start: THREE.Vector3,
    end: THREE.Vector3
): THREE.Group | null {
    const place = devicePlace(start, end);
    if (!(place.total > 0)) return null;
    let length = Math.min(place.total * 0.5, place.room * 0.9);
    if (length < place.total * 0.2) length = place.total * 0.3;
    const symbol = shape(kind, length, length * 0.16);
    symbol.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), place.direction);
    symbol.position.copy(place.middle);
    symbol.userData.length = length;
    return symbol;
}

/** The fewest pixels a symbol is long on screen: a small device grows to it. */
const SHOWN = 22;

/**
 * Grows `symbols` that would be shorter on screen than `SHOWN` pixels,
 * `height` the view's in pixels; the rest keep their true size.
 */
export function keepVisible(symbols: THREE.Object3D[], camera: THREE.Camera, height: number) {
    if (!(height > 0)) return;
    for (const symbol of symbols) {
        const length = symbol.userData.length as number | undefined;
        if (!length) continue;
        // World units a pixel spans where the symbol is.
        const perPixel =
            camera instanceof THREE.OrthographicCamera
                ? (camera.top - camera.bottom) / camera.zoom / height
                : camera instanceof THREE.PerspectiveCamera
                  ? (2 *
                        camera.position.distanceTo(symbol.position) *
                        Math.tan((camera.fov * Math.PI) / 360)) /
                    height
                  : 0;
        symbol.scale.setScalar(Math.max(1, (SHOWN * perPixel) / length));
    }
}

/** Every mesh of `group` in `color`, as the selection shows. */
export function tint(group: THREE.Object3D, color: THREE.Color) {
    group.traverse((object) => {
        if (object instanceof THREE.Mesh) {
            const own = object.material as THREE.MeshStandardMaterial;
            own.color.copy(color);
            own.emissive = color.clone().multiplyScalar(0.35);
        }
    });
}
