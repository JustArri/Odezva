import * as THREE from 'three';
import { outlineContains, type Outline } from '$lib/shapes';
import { insetLoops, oriented, signedArea } from '$lib/contours';
import { bevelField, type EdgeBevel } from '$lib/bevels';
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
import { add, cross, dot, scale, sub, tubeStations, unit, type TubeLine } from '$lib/tube';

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
            if (shape.bevels.some(Boolean)) return beveledBox(shape.min, shape.max, shape.bevels);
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
            const { start, end, radius } = shape;
            const axis = new THREE.Vector3(...end).sub(new THREE.Vector3(...start));
            const length = axis.length();
            const profile = new THREE.Shape();
            profile.absarc(0, 0, radius, 0, 2 * Math.PI, false);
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
        case 'cone': {
            const { start, end, radii } = shape;
            const axis = new THREE.Vector3(...end).sub(new THREE.Vector3(...start));
            const length = axis.length();
            const w = length > 0 ? axis.normalize() : new THREE.Vector3(0, 0, 1);
            const [u, v] = perpendicular(w);
            const loop: XZ[] = [
                [0, 0],
                [radii[0], 0],
                [radii[1], length],
                [0, length]
            ];
            return revolved([oriented(loop)], null, {
                origin: start,
                u,
                v,
                w: [w.x, w.y, w.z]
            });
        }
        case 'torus': {
            const [u, v] = profileAxes[shape.axis].map((axis) => unitAxis(axisIndex[axis]));
            const tube: XZ[] = Array.from({ length: 48 }, (_, k) => [
                shape.radius + shape.tube * Math.cos((2 * Math.PI * k) / 48),
                shape.tube * Math.sin((2 * Math.PI * k) / 48)
            ]);
            return revolved([tube], null, {
                origin: shape.center,
                u,
                v,
                w: unitAxis(axisIndex[shape.axis])
            });
        }
        case 'revolve': {
            const [a, b] = profileAxes[shape.axis].map((axis) => axisIndex[axis]);
            const w = axisIndex[shape.axis];
            // The profile's x out from the axis, its z along it from 0.
            const loops = planeShapes(shape.profile).flatMap((part) => {
                const { shape: contour, holes } = part.extractPoints(48);
                const loop = (points: THREE.Vector2[], clockwise: boolean) =>
                    oriented(
                        closedLoop(points).map(([x, z]) => [x - shape.origin[a], z] as XZ),
                        clockwise
                    );
                return [loop(contour, false), ...holes.map((hole) => loop(hole, true))];
            });
            const origin: Vec3 = [...shape.origin];
            origin[w] = 0;
            const caps = shape.sector
                ? planeShapes(shape.profile).map((part) => {
                      const { shape: contour, holes } = part.extractPoints(48);
                      const move = (points: THREE.Vector2[]) =>
                          closedLoop(points).map(
                              ([x, z]) => new THREE.Vector2(x - shape.origin[a], z)
                          );
                      return [move(contour), ...holes.map(move)];
                  })
                : [];
            return revolved(
                loops,
                shape.sector,
                {
                    origin,
                    u: unitAxis(a),
                    v: unitAxis(b),
                    w: unitAxis(w)
                },
                caps
            );
        }
        case 'tube':
            return tubeGeometry(shape.line, shape.radius, shape.flat);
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
 * A tube as rings along its line, their frames carried along so that they
 * don't twist, closed by disks at flat ends; round ends and sharp corners
 * come as rings from `tubeStations`.
 */
function tubeGeometry(line: TubeLine, radius: number, flat: boolean): THREE.BufferGeometry {
    const around = 32;
    const stations = tubeStations(line, radius, flat);
    const positions: number[] = [];
    const indices: number[] = [];
    let normal: Vec3 | null = null;
    for (const station of stations) {
        const along = station.along;
        const carried: Vec3 | null = normal && unit(sub(normal, scale(along, dot(normal, along))));
        const frame: Vec3 = carried ?? perpendicular(new THREE.Vector3(...along))[0];
        normal = frame;
        const side = cross(along, frame);
        for (let j = 0; j < around; j++) {
            const t = (2 * Math.PI * j) / around;
            const out = add(scale(frame, Math.cos(t)), scale(side, Math.sin(t)));
            positions.push(...add(station.center, scale(out, station.radius)));
        }
    }
    for (let i = 0; i + 1 < stations.length; i++) {
        for (let j = 0; j < around; j++) {
            const [a, a1] = [i * around + j, i * around + ((j + 1) % around)];
            const [b, b1] = [a + around, a1 + around];
            indices.push(a, a1, b, a1, b1, b);
        }
    }
    if (flat) {
        for (const [i, inward] of [
            [0, true],
            [stations.length - 1, false]
        ] as const) {
            const center = positions.length / 3;
            positions.push(...stations[i].center);
            for (let j = 0; j < around; j++) {
                const [a, a1] = [i * around + j, i * around + ((j + 1) % around)];
                indices.push(...(inward ? [center, a1, a] : [center, a, a1]));
            }
        }
    }
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
    geometry.setIndex(indices);
    geometry.computeVertexNormals();
    return geometry;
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

const unitAxis = (i: number): Vec3 => [0, 1, 2].map((k) => (k === i ? 1 : 0)) as Vec3;

function perpendicular(w: THREE.Vector3): [Vec3, Vec3] {
    const helper = Math.abs(w.x) < 0.9 ? new THREE.Vector3(1, 0, 0) : new THREE.Vector3(0, 1, 0);
    const u = new THREE.Vector3().crossVectors(w, helper).normalize();
    const v = new THREE.Vector3().crossVectors(w, u);
    return [
        [u.x, u.y, u.z],
        [v.x, v.y, v.z]
    ];
}

/** Points as (x, z), the repeated last point dropped. */
function closedLoop(points: THREE.Vector2[]): XZ[] {
    const xz = points.map((p) => [p.x, p.y] as XZ);
    const [first, last] = [xz[0], xz[xz.length - 1]];
    if (xz.length > 1 && first[0] === last[0] && first[1] === last[1]) xz.pop();
    return xz;
}

/**
 * Triangles as a geometry, each turned so its normal agrees with
 * `outward` at its centroid; those with no area left out.
 */
function soup(
    triangles: [Vec3, Vec3, Vec3][],
    outward: (at: Vec3, index: number) => Vec3
): THREE.BufferGeometry {
    const positions: number[] = [];
    for (const [index, [p, q, r]] of triangles.entries()) {
        const e1 = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        const e2 = [r[0] - p[0], r[1] - p[1], r[2] - p[2]];
        const n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0]
        ];
        if (Math.hypot(n[0], n[1], n[2]) === 0) continue;
        const at = [0, 1, 2].map((i) => (p[i] + q[i] + r[i]) / 3) as Vec3;
        const out = outward(at, index);
        if (n[0] * out[0] + n[1] * out[1] + n[2] * out[2] >= 0) positions.push(...p, ...q, ...r);
        else positions.push(...p, ...r, ...q);
    }
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', new THREE.Float32BufferAttribute(positions, 3));
    geometry.computeVertexNormals();
    return geometry;
}

type Frame = { origin: Vec3; u: Vec3; v: Vec3; w: Vec3 };

/**
 * Loops in (distance from the axis, height along it), each with the shape
 * on its left, turned about `frame`'s w from its u towards its v: whole,
 * or over `sector` with `caps` (shapes in the same plane, the first loop
 * of each its outline) closing the ends.
 */
function revolved(
    loops: XZ[][],
    sector: { start: number; sweep: number } | null,
    frame: Frame,
    caps: THREE.Vector2[][][] = []
): THREE.BufferGeometry {
    const { start, sweep } = sector ?? { start: 0, sweep: 2 * Math.PI };
    const steps = Math.max(Math.ceil((64 * sweep) / (2 * Math.PI)), 4);
    // A whole turn ends where it starts, so the seam welds.
    const angle = (j: number) => (sector || j < steps ? start + (sweep * j) / steps : start);
    const radial = (phi: number): Vec3 =>
        [0, 1, 2].map((i) => Math.cos(phi) * frame.u[i] + Math.sin(phi) * frame.v[i]) as Vec3;
    const place = ([rho, h]: XZ, j: number): Vec3 => {
        const r = radial(angle(j));
        return [0, 1, 2].map((i) => frame.origin[i] + rho * r[i] + h * frame.w[i]) as Vec3;
    };
    const triangles: [Vec3, Vec3, Vec3][] = [];
    const outwards: Vec3[] = [];
    for (const loop of loops) {
        for (let k = 0; k < loop.length; k++) {
            const [p, q] = [loop[k], loop[(k + 1) % loop.length]];
            // The shape lies left of p → q, so out is to the right.
            const [dr, dh] = [q[0] - p[0], q[1] - p[1]];
            for (let j = 0; j < steps; j++) {
                const quad = [place(p, j), place(q, j), place(q, j + 1), place(p, j + 1)];
                const mid = radial((angle(j) + angle(j) + sweep / steps) / 2);
                const out = [0, 1, 2].map((i) => dh * mid[i] - dr * frame.w[i]) as Vec3;
                for (const t of [
                    [0, 1, 2],
                    [0, 2, 3]
                ]) {
                    const triangle = t.map((i) => quad[i]) as [Vec3, Vec3, Vec3];
                    triangles.push(triangle);
                    outwards.push(out);
                }
            }
        }
    }
    for (const [j, side] of [
        [0, -1],
        [steps, 1]
    ]) {
        if (!sector) break;
        const phi = angle(j);
        const turning = radial(phi + Math.PI / 2).map((x) => side * x) as Vec3;
        for (const [contour, ...holes] of caps) {
            const faces = THREE.ShapeUtils.triangulateShape(contour, holes);
            const all = [contour, ...holes].flat();
            for (const face of faces) {
                const triangle = face.map((i) => place([all[i].x, all[i].y], j)) as [
                    Vec3,
                    Vec3,
                    Vec3
                ];
                triangles.push(triangle);
                outwards.push(turning);
            }
        }
    }
    return soup(triangles, (_, index) => outwards[index]);
}

/**
 * A beveled box's surface: a grid over the box, denser near its edges,
 * each point carried from the box shrunk by the bevels along the ray
 * through it to the surface, so the mesh stays closed.
 */
function beveledBox(min: Vec3, max: Vec3, bevels: (EdgeBevel | null)[]): THREE.BufferGeometry {
    const cut = Math.max(...bevels.map((bevel) => bevel?.size ?? 0));
    const size = Math.max(...[0, 1, 2].map((i) => max[i] - min[i]));
    // Lines per axis: eight across each bevel at both ends, a few between.
    const lines = [0, 1, 2].map((i) => {
        const [lo, hi] = [min[i], max[i]];
        const reach = Math.min(cut, (hi - lo) / 2);
        const out = new Set<number>();
        for (let k = 0; k <= 8; k++) {
            out.add(lo + (reach * k) / 8);
            out.add(hi - (reach * k) / 8);
        }
        const middle = Math.max(Math.ceil((hi - lo - 2 * reach) / (size / 16)), 1);
        for (let k = 0; k <= middle; k++)
            out.add(lo + reach + ((hi - lo - 2 * reach) * k) / middle);
        return [...out].sort((p, q) => p - q);
    });
    const inner = (p: Vec3) =>
        [0, 1, 2].map((i) => Math.min(Math.max(p[i], min[i] + cut), max[i] - cut)) as Vec3;
    const carry = (p: Vec3): Vec3 => {
        const q = inner(p);
        let [inside, outside] = [0, 1];
        const at = (t: number) => [0, 1, 2].map((i) => q[i] + t * (p[i] - q[i])) as Vec3;
        if (bevelField(min, max, bevels, p)[0] <= 0) return p;
        for (let k = 0; k < 50; k++) {
            const mid = (inside + outside) / 2;
            if (bevelField(min, max, bevels, at(mid))[0] <= 0) inside = mid;
            else outside = mid;
        }
        return at((inside + outside) / 2);
    };
    const triangles: [Vec3, Vec3, Vec3][] = [];
    for (let k = 0; k < 3; k++) {
        const [a, b] = [(k + 1) % 3, (k + 2) % 3];
        for (const at of [min[k], max[k]]) {
            const point = (i: number, j: number) => {
                const p: Vec3 = [0, 0, 0];
                p[k] = at;
                p[a] = lines[a][i];
                p[b] = lines[b][j];
                return carry(p);
            };
            const grid = lines[a].map((_, i) => lines[b].map((_, j) => point(i, j)));
            for (let i = 0; i + 1 < lines[a].length; i++) {
                for (let j = 0; j + 1 < lines[b].length; j++) {
                    const [p, q, r, s] = [
                        grid[i][j],
                        grid[i + 1][j],
                        grid[i + 1][j + 1],
                        grid[i][j + 1]
                    ];
                    triangles.push([p, q, r], [p, r, s]);
                }
            }
        }
    }
    return soup(triangles, (centroid) => bevelField(min, max, bevels, centroid)[1]);
}

/** A solid's surface where it is, welded so it is closed, for the CSG. */
function brushOf(placed: Placed): Brush {
    const source = geometryOf(placed.solid);
    source.applyMatrix4(matrixOf(placed.world));
    const bare = new THREE.BufferGeometry();
    bare.setAttribute('position', source.getAttribute('position'));
    if (source.index) bare.setIndex(source.index);
    const welded = mergeVertices(bare, 1e-9);
    // A mirror turns the triangles inside out: turn them back.
    if (matrixOf(placed.world).determinant() < 0 && welded.index) {
        const index = welded.index.array;
        for (let k = 0; k + 2 < index.length; k += 3)
            [index[k + 1], index[k + 2]] = [index[k + 2], index[k + 1]];
    }
    const brush = new Brush(welded);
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

/**
 * The edges where two faces of a closed surface meet at more than `angle`
 * degrees, its vertices joined by position. Unlike three's EdgesGeometry it
 * leaves out edges of one face only: on a closed surface those are cracks
 * where a strip's vertices miss the next face's (T-junctions), not edges.
 */
export function featureEdges(geometry: THREE.BufferGeometry, angle: number): THREE.BufferGeometry {
    const position = geometry.getAttribute('position');
    const index = geometry.getIndex();
    const count = index ? index.count : position.count;
    const at = (i: number) => (index ? index.getX(i) : i);
    const ids = new Map<string, number>();
    const points: THREE.Vector3[] = [];
    const id = (vertex: number) => {
        const point = new THREE.Vector3().fromBufferAttribute(position, vertex);
        const key = `${point.x.toFixed(6)},${point.y.toFixed(6)},${point.z.toFixed(6)}`;
        let found = ids.get(key);
        if (found == null) {
            found = points.length;
            ids.set(key, found);
            points.push(point);
        }
        return found;
    };
    const normals: THREE.Vector3[] = [];
    const faces = new Map<string, { a: number; b: number; faces: number[] }>();
    const triangle = new THREE.Triangle();
    for (let i = 0; i + 2 < count; i += 3) {
        const corners = [id(at(i)), id(at(i + 1)), id(at(i + 2))];
        if (new Set(corners).size < 3) continue;
        const face = normals.length;
        triangle.set(points[corners[0]], points[corners[1]], points[corners[2]]);
        normals.push(triangle.getNormal(new THREE.Vector3()));
        for (let e = 0; e < 3; e++) {
            const [a, b] = [corners[e], corners[(e + 1) % 3]].sort((x, y) => x - y);
            const key = `${a}_${b}`;
            const entry = faces.get(key);
            if (entry) entry.faces.push(face);
            else faces.set(key, { a, b, faces: [face] });
        }
    }
    const threshold = Math.cos((angle * Math.PI) / 180);
    const lines: number[] = [];
    for (const { a, b, faces: around } of faces.values()) {
        if (around.length !== 2) continue;
        if (normals[around[0]].dot(normals[around[1]]) > threshold) continue;
        lines.push(...points[a].toArray(), ...points[b].toArray());
    }
    const edges = new THREE.BufferGeometry();
    edges.setAttribute('position', new THREE.Float32BufferAttribute(lines, 3));
    return edges;
}

/** A sheet's face as a flat polygon, triangulated around its holes in the plane it spans. */
export function sheetGeometry(points: Vec3[], holes: Vec3[][] = []): THREE.BufferGeometry {
    const vectors = points.map((p) => new THREE.Vector3(...p));
    const normal = new THREE.Vector3();
    for (let k = 0; k < vectors.length; k++) {
        const [a, c] = [vectors[k], vectors[(k + 1) % vectors.length]];
        normal.x += (a.y - c.y) * (a.z + c.z);
        normal.y += (a.z - c.z) * (a.x + c.x);
        normal.z += (a.x - c.x) * (a.y + c.y);
    }
    const across = [normal.x, normal.y, normal.z].map(Math.abs);
    const drop = across.indexOf(Math.max(...across));
    const [u, v] = [0, 1, 2].filter((i) => i !== drop);
    const flat = (loop: Vec3[]) => loop.map((p) => new THREE.Vector2(p[u], p[v]));
    const all = [...points, ...holes.flat()];
    const geometry = new THREE.BufferGeometry().setFromPoints(
        all.map((p) => new THREE.Vector3(...p))
    );
    if (points.length > 2) {
        geometry.setIndex(THREE.ShapeUtils.triangulateShape(flat(points), holes.map(flat)).flat());
    }
    return geometry;
}
