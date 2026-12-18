import * as THREE from 'three';
import type { Outline } from '$lib/shapes';
import { axisIndex, profileAxes, type Affine3, type Solid, type Vec3 } from '$lib/solids';

/** An affine map as a three.js matrix. */
export const matrixOf = (map: Affine3): THREE.Matrix4 => {
    const { m, o } = map;
    return new THREE.Matrix4().set(...m[0], o[0], ...m[1], o[1], ...m[2], o[2], 0, 0, 0, 1);
};

/** A plane outline as a three.js shape in its own x–z, read as x–y. */
export function planeShape(shape: Outline): THREE.Shape {
    const out = new THREE.Shape();
    switch (shape.kind) {
        case 'polygon':
            shape.points.forEach(([x, z], i) => (i ? out.lineTo(x, z) : out.moveTo(x, z)));
            out.closePath();
            return out;
        case 'ellipse': {
            const [cx, cz] = shape.center;
            out.absellipse(cx, cz, shape.axes[0][0], shape.axes[1][1], 0, 2 * Math.PI, false, 0);
            return out;
        }
        case 'ring': {
            const { center, inner, outer, sector } = shape;
            const [cx, cz] = center;
            if (!sector) {
                out.absarc(cx, cz, outer, 0, 2 * Math.PI, false);
                if (inner > 0) {
                    const hole = new THREE.Path();
                    hole.absarc(cx, cz, inner, 0, 2 * Math.PI, true);
                    out.holes.push(hole);
                }
                return out;
            }
            const end = sector.start + sector.sweep;
            out.absarc(cx, cz, outer, sector.start, end, false);
            if (inner > 0) out.absarc(cx, cz, inner, end, sector.start, true);
            else out.lineTo(cx, cz);
            out.closePath();
            return out;
        }
    }
}

/** A solid's geometry in its own frame. */
export function geometryOf(shape: Solid): THREE.BufferGeometry {
    switch (shape.kind) {
        case 'box': {
            const size = [0, 1, 2].map((i) => Math.max(shape.max[i] - shape.min[i], 1e-9));
            const geometry = new THREE.BoxGeometry(size[0], size[1], size[2]);
            geometry.translate(
                ...([0, 1, 2].map((i) => (shape.min[i] + shape.max[i]) / 2) as Vec3)
            );
            return geometry;
        }
        case 'ellipsoid': {
            const geometry = new THREE.SphereGeometry(1, 48, 24);
            geometry.scale(...shape.radii);
            geometry.translate(...shape.center);
            return geometry;
        }
        case 'cylinder': {
            const { start, end, radius, inner } = shape;
            const axis = new THREE.Vector3(...end).sub(new THREE.Vector3(...start));
            const length = axis.length();
            const profile = new THREE.Shape();
            profile.absarc(0, 0, radius, 0, 2 * Math.PI, false);
            if (inner > 0) {
                const hole = new THREE.Path();
                hole.absarc(0, 0, inner, 0, 2 * Math.PI, true);
                profile.holes.push(hole);
            }
            const geometry = new THREE.ExtrudeGeometry(profile, {
                depth: Math.max(length, 1e-9),
                bevelEnabled: false,
                curveSegments: 48
            });
            const turn = new THREE.Quaternion().setFromUnitVectors(
                new THREE.Vector3(0, 0, 1),
                length > 0 ? axis.normalize() : new THREE.Vector3(0, 0, 1)
            );
            geometry.applyQuaternion(turn);
            geometry.translate(...start);
            return geometry;
        }
        case 'extrusion': {
            const geometry = new THREE.ExtrudeGeometry(planeShape(shape.profile), {
                depth: Math.max(shape.to - shape.from, 1e-9),
                bevelEnabled: false,
                curveSegments: 48
            });
            // The profile's x and y, and the depth, to its axes.
            const [a, b] = profileAxes[shape.axis].map((axis) => axisIndex[axis]);
            const w = axisIndex[shape.axis];
            const rows = [0, 1, 2].map(() => [0, 0, 0, 0]);
            rows[a][0] = 1;
            rows[b][1] = 1;
            rows[w][2] = 1;
            rows[w][3] = shape.from;
            geometry.applyMatrix4(
                new THREE.Matrix4().fromArray([...rows.flat(), 0, 0, 0, 1]).transpose()
            );
            return geometry;
        }
    }
}
