import * as THREE from 'three';
import { outlineContains, type Outline } from '$lib/shapes';
import { insetLoops, oriented, signedArea } from '$lib/contours';
import type { XZ } from '$lib/transform';
import { ADDITION, Brush, Evaluator, INTERSECTION, SUBTRACTION } from 'three-bvh-csg';
import { mergeVertices } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
import {
    axisIndex,
    profileAxes,
    type Affine3,
    type Placed,
    type Solid,
    type SolidTree,
    type Vec3
} from '$lib/solids';

/** An affine map as a three.js matrix. */
export const matrixOf = (map: Affine3): THREE.Matrix4 => {
    const { m, o } = map;
    return new THREE.Matrix4().set(...m[0], o[0], ...m[1], o[1], ...m[2], o[2], 0, 0, 0, 1);
};

/**
 * A plane outline as three.js shapes in its own x–z, read as x–y: one, or
 * for loops each counterclockwise loop with the clockwise ones inside it
 * as holes. A trace's parts overlap, which a solid's surface can show.
 */
export function planeShapes(shape: Outline): THREE.Shape[] {
    if (shape.kind !== 'loops') return [planeShape(shape)];
    const outer = shape.loops.filter((loop) => signedArea(loop) > 0);
    const holes = shape.loops.filter((loop) => signedArea(loop) <= 0);
    const toVectors = (loop: XZ[]) => loop.map(([x, z]) => new THREE.Vector2(x, z));
    return outer.map((loop) => {
        const out = new THREE.Shape(toVectors(loop));
        for (const hole of holes) {
            if (outlineContains({ kind: 'polygon', points: loop }, hole[0]))
                out.holes.push(new THREE.Path(toVectors(hole)));
        }
        return out;
    });
}

/** A plane outline but loops as a three.js shape in its own x–z, read as x–y. */
function planeShape(shape: Exclude<Outline, { kind: 'loops' }>): THREE.Shape {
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
            const depth = Math.max(shape.to - shape.from, 1e-9);
            const geometry = shape.taper
                ? taperedPrism(planeShapes(shape.profile), depth, depth * shape.taper)
                : new THREE.ExtrudeGeometry(planeShapes(shape.profile), {
                      depth,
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

/**
 * The shapes swept from z = 0 to `depth`, their sides moved in by `inset`
 * at the top (out when negative), each corner along its miter.
 */
function taperedPrism(shapes: THREE.Shape[], depth: number, inset: number): THREE.BufferGeometry {
    const positions: number[] = [];
    const triangle = (a: number[], b: number[], c: number[]) => positions.push(...a, ...b, ...c);
    for (const shape of shapes) {
        const { shape: contour, holes } = shape.extractPoints(48);
        const loop = (points: THREE.Vector2[], clockwise: boolean): XZ[] => {
            const xz = points.map((p) => [p.x, p.y] as XZ);
            if (
                xz.length > 1 &&
                xz[0][0] === xz[xz.length - 1][0] &&
                xz[0][1] === xz[xz.length - 1][1]
            )
                xz.pop();
            return oriented(xz, clockwise);
        };
        const bottom = [loop(contour, false), ...holes.map((hole) => loop(hole, true))];
        const top = insetLoops(bottom, inset);
        for (const [k, ring] of bottom.entries()) {
            const n = ring.length;
            for (let i = 0; i < n; i++) {
                const j = (i + 1) % n;
                const [a, b] = [ring[i], ring[j]];
                const [c, d] = [top[k][j], top[k][i]];
                triangle([a[0], a[1], 0], [b[0], b[1], 0], [c[0], c[1], depth]);
                triangle([a[0], a[1], 0], [c[0], c[1], depth], [d[0], d[1], depth]);
            }
        }
        for (const [loops, z, up] of [
            [bottom, 0, false],
            [top, depth, true]
        ] as const) {
            const vectors = loops.map((ring) => ring.map(([x, y]) => new THREE.Vector2(x, y)));
            const faces = THREE.ShapeUtils.triangulateShape(vectors[0], vectors.slice(1));
            const all = vectors.flat();
            for (const [a, b, c] of faces) {
                const [p, q, r] = [all[a], all[b], all[c]].map((v) => [v.x, v.y, z]);
                if (up) triangle(p, q, r);
                else triangle(p, r, q);
            }
        }
    }
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
    geometry.computeVertexNormals();
    return geometry;
}

/** A solid's surface where it is, welded so it is closed, for the CSG. */
function brushOf(placed: Placed): Brush {
    const source = geometryOf(placed.solid);
    source.applyMatrix4(matrixOf(placed.world));
    const bare = new THREE.BufferGeometry();
    bare.setAttribute('position', source.getAttribute('position'));
    if (source.index) bare.setIndex(source.index);
    const brush = new Brush(mergeVertices(bare, 1e-9));
    source.dispose();
    bare.dispose();
    brush.updateMatrixWorld();
    return brush;
}

const operations = { union: ADDITION, subtract: SUBTRACTION, intersect: INTERSECTION };

/**
 * A boolean's surface where it is, flat shaded: its operands combined by
 * three-bvh-csg. Plain solids come out as they go in.
 */
export function treeGeometry(tree: SolidTree): THREE.BufferGeometry {
    const evaluator = new Evaluator();
    evaluator.attributes = ['position'];
    evaluator.useGroups = false;
    const brushes: Brush[] = [];
    const evaluate = (node: SolidTree): Brush => {
        if (node.kind === 'solid') {
            const brush = brushOf(node.placed);
            brushes.push(brush);
            return brush;
        }
        const [first, ...rest] = node.operands.map(evaluate);
        let result = first;
        for (const next of rest) {
            result = evaluator.evaluate(result, next, operations[node.operation]);
            brushes.push(result);
        }
        return result;
    };
    const result = evaluate(tree);
    const geometry = result.geometry.index
        ? result.geometry.toNonIndexed()
        : result.geometry.clone();
    geometry.computeVertexNormals();
    for (const brush of brushes) brush.geometry.dispose();
    return geometry;
}
