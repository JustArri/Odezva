/**
 * Excitations that are no device on a path, as the 3D views draw them: a
 * plane wave's travel and E, a waveguide port's face and a current
 * density's region.
 */

import * as THREE from 'three';
import type { ExcitationKindExprInfo, ExprInfo, Face } from '$lib/generated/editor/models';
import { constant } from '$lib/geometry';
import { axisIndex, type Box3, type Vec3 } from '$lib/solids';

const value = (info: ExprInfo | undefined | null) => (info ? constant(info.value) : null);

/** A face of `box` as a flat quad. */
export function faceQuad(box: Box3, face: Face, material: THREE.Material): THREE.Mesh {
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

const see = (color: THREE.ColorRepresentation, opacity: number) =>
    new THREE.MeshBasicMaterial({
        color,
        transparent: true,
        opacity,
        depthWrite: false,
        side: THREE.DoubleSide
    });

/** A plane wave's travel and its E, as arrows into `outer`'s middle. */
function planeWave(
    kind: ExcitationKindExprInfo & { type: 'plane_wave' },
    outer: Box3,
    color: THREE.ColorRepresentation
) {
    const [theta, phi, psi] = [
        value(kind.direction.theta),
        value(kind.direction.phi),
        value(kind.polarization.angle)
    ];
    if (theta == null || phi == null || psi == null) return [];
    const rad = Math.PI / 180;
    const [st, ct, sp, cp, ss, cs] = [theta, theta, phi, phi, psi, psi].map((angle, k) =>
        k % 2 ? Math.cos(angle * rad) : Math.sin(angle * rad)
    );
    const center = new THREE.Vector3(
        ...([0, 1, 2].map((i) => (outer.min[i] + outer.max[i]) / 2) as Vec3)
    );
    const span = Math.max(...[0, 1, 2].map((i) => outer.max[i] - outer.min[i]));
    const k = new THREE.Vector3(st * cp, st * sp, ct);
    const e = new THREE.Vector3(cs * ct * cp - ss * sp, cs * ct * sp + ss * cp, -cs * st);
    const length = span * 0.45;
    const tail = center.clone().addScaledVector(k, -span * 0.9);
    return [
        new THREE.ArrowHelper(k, tail, length, color, length * 0.2, length * 0.1),
        new THREE.ArrowHelper(e, tail, length * 0.5, 0xd9534f, length * 0.12, length * 0.06)
    ];
}

/** A waveguide port's part of its face of `outer`. */
function waveguideFace(
    kind: ExcitationKindExprInfo & { type: 'waveguide_port' },
    outer: Box3,
    color: THREE.ColorRepresentation
) {
    // A rectangle takes its part of the face; the face's own axis keeps the domain's.
    const rectangle = kind.region && 'min' in kind.region ? kind.region : null;
    const pick = (corner: 'min' | 'max', i: number) =>
        (rectangle && value(rectangle[corner][(['x', 'y', 'z'] as const)[i]])) ?? outer[corner][i];
    const area: Box3 = {
        min: [0, 1, 2].map((i) => pick('min', i)) as Vec3,
        max: [0, 1, 2].map((i) => pick('max', i)) as Vec3
    };
    return [faceQuad(area, kind.face, see(color, 0.3))];
}

/** A current density's region, see-through with its edges. */
function densityRegion(
    kind: ExcitationKindExprInfo & { type: 'current_density' },
    color: THREE.ColorRepresentation
) {
    const corner = (p: typeof kind.region.min) => [value(p.x), value(p.y), value(p.z)];
    const [a, b] = [corner(kind.region.min), corner(kind.region.max)];
    if ([...a, ...b].some((v) => v == null)) return [];
    const [lo, hi] = [0, 1, 2]
        .map((i) => [Math.min(a[i]!, b[i]!), Math.max(a[i]!, b[i]!)])
        .reduce(
            ([lo, hi], [l, h]) => [
                [...lo, l],
                [...hi, h]
            ],
            [[] as number[], [] as number[]]
        );
    const size = [0, 1, 2].map((i) => Math.max(hi[i] - lo[i], 1e-9)) as Vec3;
    const box = new THREE.BoxGeometry(...size);
    box.translate(...([0, 1, 2].map((i) => (lo[i] + hi[i]) / 2) as Vec3));
    const fill = new THREE.Mesh(box, see(color, 0.18));
    const edges = new THREE.LineSegments(
        new THREE.EdgesGeometry(box),
        new THREE.LineBasicMaterial({ color })
    );
    return [fill, edges];
}

/**
 * What draws an excitation that is no device on a path, `outer` the
 * domain's box; nothing for the others, which draw as devices.
 */
export function excitationMarks(
    kind: ExcitationKindExprInfo,
    outer: Box3,
    color: THREE.ColorRepresentation
): THREE.Object3D[] {
    if (kind.type === 'plane_wave') return planeWave(kind, outer, color);
    if (kind.type === 'waveguide_port') return waveguideFace(kind, outer, color);
    if (kind.type === 'current_density') return densityRegion(kind, color);
    return [];
}
