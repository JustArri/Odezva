import type {
    Anchor,
    Axis,
    Dimension,
    ExprInfo,
    NodeInfo,
    NodeRef,
    PointExprInfo,
    ProjectDetails,
    ShapeExprInfo,
    VertexExprInfo
} from '$lib/generated/editor/models';
import { arcThrough, insetLoops, oriented } from '$lib/contours';
import { constant } from '$lib/geometry';
import { nodeOf } from '$lib/nodes';
import { axesOf } from '$lib/points';
import {
    IDENTITY3,
    apply3,
    axisIndex,
    nodeWorld3,
    profileAxes,
    solid,
    solidBounds,
    type Affine3,
    type Vec3
} from '$lib/solids';
import { ancestors } from '$lib/transform';
import { lineEnds, lineMiddle } from '$lib/tube';

/** Joins the faces meeting at an edge or corner: `x_max·z_max`. */
export const MEET = '·';

/**
 * A named point of a shape in its own coordinates; a flat face's corners;
 * its frame's normal w, out of the shape, where it has one (the node's z
 * otherwise).
 */
export type Feature = { name: string; point: Vec3; face: Vec3[] | null; normal?: Vec3 };

const num = (info: ExprInfo | null | undefined): number | null => (info ? constant(info.value) : 0);

function vec(point: PointExprInfo | null | undefined): Vec3 | null {
    const xyz = [num(point?.x), num(point?.y), num(point?.z)];
    return xyz.some((v) => v == null) ? null : (xyz as Vec3);
}

const middle = (a: Vec3, b: Vec3): Vec3 => [
    (a[0] + b[0]) / 2,
    (a[1] + b[1]) / 2,
    (a[2] + b[2]) / 2
];

function boundsMiddle(points: Vec3[]): Vec3 {
    return [0, 1, 2].map((i) => {
        const values = points.map((p) => p[i]);
        return (Math.min(...values) + Math.max(...values)) / 2;
    }) as Vec3;
}

function boxFeatures(min: Vec3, max: Vec3, axes: Axis[]): Feature[] {
    const features: Feature[] = [{ name: 'center', point: middle(min, max), face: null }];
    const found: [number, Feature][] = [];
    for (let choice = 1; choice < 3 ** axes.length; choice++) {
        const point = middle(min, max);
        const names: string[] = [];
        const fixed: Axis[] = [];
        let rest = choice;
        const out: Vec3 = [0, 0, 0];
        for (const axis of axes) {
            const pick = rest % 3;
            rest = Math.floor(rest / 3);
            if (pick === 0) continue;
            const high = pick === 2;
            const i = axisIndex[axis];
            point[i] = high ? max[i] : min[i];
            out[i] = high ? 1 : -1;
            names.push(`${axis}_${high ? 'max' : 'min'}`);
            fixed.push(axis);
        }
        let face: Vec3[] | null = null;
        if (fixed.length === 1 && axes.length > 1) {
            const free = axes.filter((axis) => axis !== fixed[0]);
            const corner = (picks: boolean[]): Vec3 => {
                const c = [...point] as Vec3;
                free.forEach((axis, k) => {
                    const i = axisIndex[axis];
                    c[i] = picks[k] ? max[i] : min[i];
                });
                return c;
            };
            face =
                free.length === 1
                    ? [corner([false]), corner([true])]
                    : [
                          corner([false, false]),
                          corner([true, false]),
                          corner([true, true]),
                          corner([false, true])
                      ];
        }
        found.push([
            names.length,
            { name: names.join(MEET), point, face, normal: unit(out) ?? undefined }
        ]);
    }
    found.sort((a, b) => a[0] - b[0]);
    return features.concat(found.map(([, feature]) => feature));
}

/**
 * Each side's normal in the x–z plane, out of the loop whichever way it
 * runs.
 */
function outwardNormals(corners: Vec3[]): Vec3[] {
    const n = corners.length;
    let area = 0;
    for (let k = 0; k < n; k++) {
        const [a, b] = [corners[k], corners[(k + 1) % n]];
        area += a[0] * b[2] - b[0] * a[2];
    }
    const sign = area >= 0 ? 1 : -1;
    return corners.map((a, k) => {
        const b = corners[(k + 1) % n];
        const d = [b[0] - a[0], b[2] - a[2]];
        const length = Math.hypot(d[0], d[1]) || Number.MIN_VALUE;
        return [(sign * d[1]) / length, 0, (-sign * d[0]) / length] as Vec3;
    });
}

const add = (a: Vec3, b: Vec3): Vec3 => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];

/**
 * A polygon loop's corners and sides, named after `prefix`; an arc's
 * middle lies on it. Normals point out of the solid: into a `hole`.
 */
function loopFeatures(vertices: VertexExprInfo[], prefix: string, hole = false): Feature[] | null {
    const points = vertices.map((v) => vec(v as PointExprInfo));
    if (points.some((p) => !p)) return null;
    const corners = points as Vec3[];
    const list: Feature[] = [];
    // An arc's middle runs along its chord, so the chord's normal is the arc's there.
    const normals = outwardNormals(corners).map((n) => (hole ? (n.map((v) => -v) as Vec3) : n));
    corners.forEach((corner, k) => {
        const nextIndex = (k + 1) % corners.length;
        const next = corners[nextIndex];
        const before = normals[(k + corners.length - 1) % corners.length];
        list.push({
            name: `${prefix}corner ${k}`,
            point: corner,
            face: null,
            normal: unit(add(before, normals[k])) ?? undefined
        });
        const through = vertices[nextIndex].through ? vec(vertices[nextIndex].through) : null;
        const arc = through
            ? arcThrough([corner[0], corner[2]], [through[0], through[2]], [next[0], next[2]])
            : null;
        if (arc && arc.kind === 'arc') {
            const t = arc.start + arc.sweep / 2;
            const on: Vec3 = [
                arc.center[0] + arc.radius * Math.cos(t),
                0,
                arc.center[1] + arc.radius * Math.sin(t)
            ];
            list.push({ name: `${prefix}side ${k}`, point: on, face: null, normal: normals[k] });
        } else
            list.push({
                name: `${prefix}side ${k}`,
                point: middle(corner, next),
                face: [corner, next],
                normal: normals[k]
            });
    });
    return list;
}

/** A plane profile's straight corners in its own (x, z), if it has them. */
function profileCorners(profile: ShapeExprInfo): [number, number][] | null {
    if (profile.type === 'polygon') {
        const points = profile.points.map((v) => vec(v as PointExprInfo));
        if (points.some((p) => !p)) return null;
        return points.map((p) => [p![0], p![2]]);
    }
    if (profile.type === 'box') {
        const [a, b] = [vec(profile.min), vec(profile.max)];
        if (!a || !b) return null;
        return [
            [a[0], a[2]],
            [b[0], a[2]],
            [b[0], b[2]],
            [a[0], b[2]]
        ];
    }
    return null;
}

function profileCenter(profile: ShapeExprInfo): [number, number] | null {
    if (profile.type === 'circle' || profile.type === 'ellipse' || profile.type === 'ring') {
        const c = vec(profile.center);
        return c ? [c[0], c[2]] : null;
    }
    const corners = profileCorners(profile);
    if (!corners) return null;
    const m = boundsMiddle(corners.map(([u, v]) => [u, 0, v]));
    return [m[0], m[2]];
}

/**
 * A shape's named features, in its own coordinates, as the editor names
 * them; `null` while a field has no value.
 */
export function features(shape: ShapeExprInfo, dimension: Dimension): Feature[] | null {
    const center = (point: Vec3): Feature => ({ name: 'center', point, face: null });
    switch (shape.type) {
        case 'box': {
            const [min, max] = [vec(shape.min), vec(shape.max)];
            return min && max ? boxFeatures(min, max, axesOf(dimension)) : null;
        }
        case 'polygon': {
            const outer = loopFeatures(shape.points, '');
            const holes = (shape.holes ?? []).map((hole, h) =>
                loopFeatures(hole, `hole ${h}${MEET}`, true)
            );
            if (!outer || holes.some((hole) => !hole)) return null;
            const points = shape.points.map((v) => vec(v as PointExprInfo)) as Vec3[];
            return [center(boundsMiddle(points)), ...outer, ...(holes.flat() as Feature[])];
        }
        case 'path': {
            const line = shape.points.map((v) => vec(v as PointExprInfo));
            if (line.some((p) => !p) || !line.length) return null;
            const points = line as Vec3[];
            const last = points.length - 1;
            const along = (from: Vec3, to: Vec3) => unit(sub(to, from)) ?? undefined;
            return [
                center(boundsMiddle(points)),
                {
                    name: 'start',
                    point: points[0],
                    face: null,
                    normal: last > 0 ? along(points[1], points[0]) : undefined
                },
                {
                    name: 'end',
                    point: points[last],
                    face: null,
                    normal: last > 0 ? along(points[last - 1], points[last]) : undefined
                },
                ...points.map((point, k) => ({ name: `corner ${k}`, point, face: null }))
            ];
        }
        case 'circle':
        case 'ellipse':
        case 'ring':
        case 'sphere':
        case 'ellipsoid':
        case 'torus': {
            const c = vec(shape.center);
            return c ? [center(c)] : null;
        }
        // A loft is a node; the server gives its features.
        case 'loft':
            return null;
        case 'revolve': {
            const form = solid(shape);
            const origin = shape.origin ? vec(shape.origin) : [0, 0, 0];
            if (!form || !origin) return null;
            const { min, max } = solidBounds(form);
            return [
                center(middle(min, max)),
                { name: 'origin', point: origin as Vec3, face: null }
            ];
        }
        case 'tube': {
            const form = solid(shape);
            if (form?.kind !== 'tube') return null;
            const points = shape.points.map((v) => vec(v as PointExprInfo)) as Vec3[];
            const [[start, out], [end, on]] = lineEnds(form.line);
            const [half, along] = lineMiddle(form.line);
            return [
                center(boundsMiddle(points)),
                { name: 'start', point: start, face: null, normal: out },
                { name: 'end', point: end, face: null, normal: on },
                { name: 'middle', point: half, face: null, normal: along }
            ];
        }
        case 'cylinder':
        case 'cone': {
            const [a, b] = [vec(shape.start), vec(shape.end)];
            if (!a || !b) return null;
            return [
                center(middle(a, b)),
                { name: 'start', point: a, face: null, normal: unit(sub(a, b)) ?? undefined },
                { name: 'end', point: b, face: null, normal: unit(sub(b, a)) ?? undefined }
            ];
        }
        case 'extrusion': {
            const [from, to] = [num(shape.from), num(shape.to)];
            const c = profileCenter(shape.profile);
            if (from == null || to == null || !c) return null;
            const [pa, pb] = profileAxes[shape.axis];
            const lift = ([u, v]: [number, number], w: number): Vec3 => {
                const p: Vec3 = [0, 0, 0];
                p[axisIndex[pa]] = u;
                p[axisIndex[pb]] = v;
                p[axisIndex[shape.axis]] = w;
                return p;
            };
            const mid = (from + to) / 2;
            const base = profileCorners(shape.profile);
            const degrees = shape.taper ? num(shape.taper) : 0;
            if (degrees == null) return null;
            const slope = Math.tan((degrees * Math.PI) / 180);
            // The corners where the sides have moved in, at height w.
            const at = (w: number) =>
                base ? insetLoops([oriented(base)], (w - from) * slope)[0] : null;
            const corners = base ? oriented(base) : null;
            const cap = (w: number) => at(w)?.map((p) => lift(p, w)) ?? null;
            const forward = lift([0, 0], to >= from ? 1 : -1);
            const back = forward.map((v) => -v) as Vec3;
            const list: Feature[] = [
                center(lift(c, mid)),
                { name: 'start', point: lift(c, from), face: cap(from), normal: back },
                { name: 'end', point: lift(c, to), face: cap(to), normal: forward }
            ];
            const middlePoint = lift(c, mid);
            // A side's normal: across its face, away from the middle.
            const sideNormal = (face: Vec3[], point: Vec3): Vec3 | undefined => {
                const n = unit(cross(sub(face[1], face[0]), sub(face[3], face[0])));
                if (!n) return undefined;
                return dot(n, sub(point, middlePoint)) < 0 ? (n.map((v) => -v) as Vec3) : n;
            };
            const sides: (Vec3 | undefined)[] = [];
            // Named in the profile's own order, which `oriented` may reverse.
            const flipped = base && corners && base[0] !== corners[0];
            base?.forEach((_, k) => {
                const n = base.length;
                const index = (i: number) => (flipped ? (n - 1 - i + n) % n : i);
                const p = (w: number) => at(w)![index(k)];
                const q = (w: number) => at(w)![index((k + 1) % n)];
                const side = (w: number): [number, number] => [
                    (p(w)[0] + q(w)[0]) / 2,
                    (p(w)[1] + q(w)[1]) / 2
                ];
                const face = [
                    lift(p(from), from),
                    lift(q(from), from),
                    lift(q(to), to),
                    lift(p(to), to)
                ];
                const point = lift(side(mid), mid);
                sides[k] = sideNormal(face, point);
                list.push({ name: `side ${k}`, point, face, normal: sides[k] });
                list.push({ name: `corner ${k}`, point: lift(p(mid), mid), face: null });
                for (const [end, w] of [
                    ['start', from],
                    ['end', to]
                ] as const) {
                    list.push({
                        name: `${end}${MEET}side ${k}`,
                        point: lift(side(w), w),
                        face: null
                    });
                    list.push({
                        name: `${end}${MEET}corner ${k}`,
                        point: lift(p(w), w),
                        face: null
                    });
                }
            });
            // Corners and the edges at the caps point along the sum of their faces' normals.
            const n = base?.length ?? 0;
            const sum = (...normals: (Vec3 | undefined)[]) =>
                normals.every(Boolean)
                    ? (unit(normals.reduce((a, b) => add(a!, b!), [0, 0, 0] as Vec3)!) ?? undefined)
                    : undefined;
            for (const feature of list) {
                const match = /^(?:(start|end)·)?(side|corner) (\d+)$/.exec(feature.name);
                if (!match) continue;
                const k = Number(match[3]);
                const capNormal =
                    match[1] === 'start' ? back : match[1] === 'end' ? forward : undefined;
                const own = match[2] === 'side' ? [sides[k]] : [sides[(k + n - 1) % n], sides[k]];
                feature.normal = sum(...(capNormal ? [capNormal, ...own] : own));
            }
            return list;
        }
    }
}

const normalized = (name: string) =>
    name
        .split(MEET)
        .map((part) => part.trim())
        .sort()
        .join(MEET);

export function feature(shape: ShapeExprInfo, dimension: Dimension, name: string): Feature | null {
    const wanted = normalized(name);
    return features(shape, dimension)?.find((f) => normalized(f.name) === wanted) ?? null;
}

/** A board node's named points, once its view is fetched. */
type BoardAnchors = (details: ProjectDetails, node: NodeInfo) => Feature[] | null;
let boardAnchors: BoardAnchors = () => null;

/** Lets anchors find boards' pads, from where board views are kept. */
export function useBoardAnchors(anchors: BoardAnchors) {
    boardAnchors = anchors;
}

/** A node's own named points: its shape's features, or a board's pads. */
function ownFeatures(details: ProjectDetails, node: NodeInfo): Feature[] | null {
    if (node.kind === 'object') return features(node.shape, details.domain.dimension);
    return boardAnchors(details, node);
}

/** The box names every node has on its bounds, for pickers before the bounds are known. */
export const boundsNames = (dimension: Dimension) =>
    boxFeatures([0, 0, 0], [0, 0, 0], axesOf(dimension)).map((f) => f.name);

/** A node's named points: its own, then its bounds' whose names those don't take. */
function nodeFeatures(details: ProjectDetails, node: NodeInfo): Feature[] {
    const own = ownFeatures(details, node) ?? [];
    const taken = new Set(own.map((f) => normalized(f.name)));
    const bounds = node.bounds
        ? boxFeatures(
              node.bounds.min as Vec3,
              node.bounds.max as Vec3,
              axesOf(details.domain.dimension)
          )
        : [];
    return own.concat(bounds.filter((f) => !taken.has(normalized(f.name))));
}

/** A node's feature `at`, its own or its bounds'. */
export function nodeFeature(details: ProjectDetails, node: NodeInfo, at: string): Feature | null {
    const wanted = normalized(at);
    return nodeFeatures(details, node).find((f) => normalized(f.name) === wanted) ?? null;
}

/**
 * A frame's axes u, v and w from its normal w, in the node's coordinates:
 * u is the node's x across w (its y when w lies along x); in 2D, x turned
 * as z is turned into w.
 */
export function frameAxes(normal: Vec3 | undefined, dimension: Dimension): [Vec3, Vec3, Vec3] {
    const w: Vec3 = normal ?? [0, 0, 1];
    let u: Vec3 | null;
    if (dimension === 'two') u = unit([w[2], 0, -w[0]]);
    else {
        const across = (a: Vec3): Vec3 => {
            const d = dot(a, w);
            return [a[0] - d * w[0], a[1] - d * w[1], a[2] - d * w[2]];
        };
        const x = across([1, 0, 0]);
        u = dot(x, x) > 1e-12 ? unit(x) : unit(across([0, 1, 0]));
    }
    const axis = u ?? [1, 0, 0];
    return [axis, cross(w, axis), w];
}

const nodeId = (anchor: Anchor): number | null =>
    typeof anchor.node === 'number' ? anchor.node : null;

const PLAIN: [Vec3, Vec3, Vec3] = [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1]
];

/**
 * A point's frame: the map of the node it is in, and its feature's origin
 * and axes there, along which its offsets run.
 */
export function pointFrame(
    details: ProjectDetails,
    point: PointExprInfo,
    parent: number | null | undefined
): { map: Affine3; origin: Vec3; axes: [Vec3, Vec3, Vec3] } | null {
    const anchor = point.anchor;
    if (anchor) {
        const node = nodeOf(details, nodeId(anchor));
        if (!node) return null;
        const map = nodeWorld3(details, node);
        if (!map) return null;
        if (!anchor.at) return { map, origin: [0, 0, 0], axes: PLAIN };
        const found = nodeFeature(details, node, anchor.at);
        return found
            ? {
                  map,
                  origin: found.point,
                  axes: frameAxes(found.normal, details.domain.dimension)
              }
            : null;
    }
    if (parent == null) return { map: IDENTITY3, origin: [0, 0, 0], axes: PLAIN };
    const node = nodeOf(details, parent);
    const map = node ? nodeWorld3(details, node) : null;
    return map ? { map, origin: [0, 0, 0], axes: PLAIN } : null;
}

/** Whether a point sits on the geometry: anchored, or in a node. */
export const isTied = (point: PointExprInfo, parent: number | null | undefined) =>
    !!point.anchor || parent != null;

const valueInfo = (value: number): ExprInfo => ({
    expression: String(Number(value.toPrecision(12))),
    value: { kind: 'value', value }
});

/** The point where it is, as plain coordinates; `null` while it cannot be placed. */
export function placePoint(
    details: ProjectDetails,
    point: PointExprInfo,
    parent: number | null | undefined
): PointExprInfo | null {
    if (!isTied(point, parent)) return point;
    const frame = pointFrame(details, point, parent);
    const offset = vec(point);
    if (!frame || !offset) return null;
    const local: Vec3 = [0, 1, 2].map(
        (i) => frame.origin[i] + frame.axes.reduce((sum, axis, a) => sum + axis[i] * offset[a], 0)
    ) as Vec3;
    const world = apply3(frame.map, local);
    const placed: PointExprInfo = {};
    for (const axis of axesOf(details.domain.dimension)) {
        placed[axis] = valueInfo(world[axisIndex[axis]]);
    }
    return placed;
}

function sub(a: Vec3, b: Vec3): Vec3 {
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}

const dot = (a: Vec3, b: Vec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

function cross(a: Vec3, b: Vec3): Vec3 {
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
}

function unit(a: Vec3): Vec3 | null {
    const length = Math.sqrt(dot(a, a));
    return length > 0 && Number.isFinite(length) ? (a.map((v) => v / length) as Vec3) : null;
}

/** The ends of an edge across the gap between two facing flat faces. */
export function gap(first: Vec3[], second: Vec3[]): [Vec3, Vec3] | string {
    const plane = (face: Vec3[]) => {
        const origin = face[0];
        const u = face[1] ? unit(sub(face[1], origin)) : null;
        if (!u) return null;
        if (face.length === 2) {
            const normal = unit([u[2], 0, -u[0]]);
            return normal ? { origin, tangents: [u], normal } : null;
        }
        const normal = face
            .slice(2)
            .map((c) => unit(cross(u, sub(c, origin))))
            .find((n) => n);
        return normal ? { origin, tangents: [u, cross(normal, u)], normal } : null;
    };
    const [a, b] = [plane(first), plane(second)];
    if (!a || !b) return 'a face has no area';
    if (Math.abs(dot(a.normal, b.normal)) < 1 - 1e-9) return 'the faces are not parallel';
    const distance = dot(sub(b.origin, a.origin), a.normal);
    const size = Math.max(...first.concat(second).flat().map(Math.abs));
    if (Math.abs(distance) <= 1e-9 * size) return 'the faces lie in one plane';
    let mid = [...a.origin] as Vec3;
    for (const t of a.tangents) {
        const range = (face: Vec3[]) => {
            const values = face.map((c) => dot(sub(c, a.origin), t));
            return [Math.min(...values), Math.max(...values)];
        };
        const [[a0, a1], [b0, b1]] = [range(first), range(second)];
        const [low, high] = [Math.max(a0, b0), Math.min(a1, b1)];
        if (low > high) return 'the faces do not overlap';
        mid = mid.map((v, i) => v + (t[i] * (low + high)) / 2) as Vec3;
    }
    return [mid, mid.map((v, i) => v + a.normal[i] * distance) as Vec3];
}

/** A gap's world faces from the anchors of its two ends. */
function gapEnds(
    details: ProjectDetails,
    position: PointExprInfo,
    end: PointExprInfo | null | undefined
): [PointExprInfo, PointExprInfo] | null {
    const face = (point: PointExprInfo | null | undefined) => {
        const anchor = point?.anchor;
        const node = anchor ? nodeOf(details, nodeId(anchor)) : undefined;
        if (!anchor?.at || !node) return null;
        const found = nodeFeature(details, node, anchor.at);
        const map = nodeWorld3(details, node);
        return found?.face && map ? found.face.map((c) => apply3(map, c)) : null;
    };
    const [first, second] = [face(position), face(end)];
    if (!first || !second) return null;
    const ends = gap(first, second);
    if (typeof ends === 'string') return null;
    const point = (world: Vec3): PointExprInfo => {
        const placed: PointExprInfo = {};
        for (const axis of axesOf(details.domain.dimension)) {
            placed[axis] = valueInfo(world[axisIndex[axis]]);
        }
        return placed;
    };
    return [point(ends[0]), point(ends[1])];
}

const POINT_KEYS = new Set(['anchor', 'x', 'y', 'z']);

function isPoint(value: unknown): value is PointExprInfo {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
    const keys = Object.keys(value);
    return (
        (keys.length > 0 &&
            keys.every((key) => POINT_KEYS.has(key)) &&
            keys.some((key) => key !== 'anchor')) ||
        (keys.length === 1 && keys[0] === 'anchor')
    );
}

/** A copy of `value` with every point placed; a box's corners kept in order. */
function placeAll(
    details: ProjectDetails,
    value: unknown,
    parent: number | null | undefined
): unknown {
    if (isPoint(value)) return placePoint(details, value, parent) ?? value;
    if (Array.isArray(value)) return value.map((entry) => placeAll(details, entry, parent));
    if (!value || typeof value !== 'object') return value;
    const copy = Object.fromEntries(
        Object.entries(value).map(([key, entry]) => [key, placeAll(details, entry, parent)])
    ) as Record<string, unknown>;
    if (isPoint(copy.min) && isPoint(copy.max)) {
        const [min, max] = [copy.min as PointExprInfo, copy.max as PointExprInfo];
        for (const axis of ['x', 'y', 'z'] as const) {
            const [low, high] = [min[axis], max[axis]];
            if (low && high && (constant(low.value) ?? 0) > (constant(high.value) ?? 0)) {
                [min[axis], max[axis]] = [high, low];
            }
        }
    }
    return copy;
}

type Placeable = { parent?: NodeRef | null; gap?: boolean };

/**
 * An element, excitation or output with every point where it is: what the
 * model gives the solvers, so views draw it there. Unchanged when nothing
 * ties it to the geometry.
 */
export function placed<T extends Placeable>(details: ProjectDetails, entity: T): T {
    const parent = typeof entity.parent === 'number' ? entity.parent : null;
    const tied = JSON.stringify(entity).includes('"anchor"');
    if (parent == null && !tied && !entity.gap) return entity;
    const copy = placeAll(details, entity, parent) as T & {
        position?: PointExprInfo;
        end?: PointExprInfo | null;
        kind?: { position?: PointExprInfo; end?: PointExprInfo | null };
    };
    if (entity.gap) {
        const source = entity as unknown as typeof copy;
        const holder = 'position' in source && source.position ? source : source.kind;
        const target = 'position' in copy && copy.position ? copy : copy.kind;
        if (holder?.position && target) {
            const ends = gapEnds(details, holder.position, holder.end);
            if (ends) [target.position, target.end] = ends;
        }
    }
    return copy;
}

/** The project with its elements, excitations and outputs placed, for views. */
export function withPlacedLoads(details: ProjectDetails): ProjectDetails {
    return {
        ...details,
        elements: details.elements.map((entity) => placed(details, entity)),
        excitations: details.excitations.map((entity) => placed(details, entity)),
        outputs: details.outputs.map((entity) => placed(details, entity))
    };
}

/**
 * The offsets that put a tied point at `world`: the inverse of its frame,
 * less its anchor's origin. `null` while the frame is not known or not
 * invertible.
 */
export function offsetsFor(
    details: ProjectDetails,
    point: PointExprInfo,
    parent: number | null | undefined,
    world: Vec3
): Vec3 | null {
    const frame = pointFrame(details, point, parent);
    if (!frame) return null;
    const { m, o } = frame.map;
    const det =
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) -
        m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) +
        m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if (!det || !Number.isFinite(det)) return null;
    const cof = (r: number, c: number) => {
        const [r0, r1] = [(r + 1) % 3, (r + 2) % 3];
        const [c0, c1] = [(c + 1) % 3, (c + 2) % 3];
        return m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    };
    const d = sub(world, o);
    const local = [0, 1, 2].map(
        (row) => (cof(0, row) * d[0] + cof(1, row) * d[1] + cof(2, row) * d[2]) / det
    ) as Vec3;
    const from = sub(local, frame.origin);
    return frame.axes.map((axis) => dot(axis, from)) as Vec3;
}

/** A node's anchors for pickers: its own features' names, then its bounds'. */
export function anchorNames(details: ProjectDetails, node: NodeInfo): string[] {
    const found = ownFeatures(details, node);
    // A drawn board's copper and vias have their own anchors only.
    if (found && node.kind !== 'object' && node.kind !== 'board') return found.map((f) => f.name);
    const own = (found ?? []).map((f) => f.name);
    const taken = new Set(own.map(normalized));
    return own.concat(
        boundsNames(details.domain.dimension).filter((name) => !taken.has(normalized(name)))
    );
}

/** A node's path from the top, as anchors and parents may name it. */
export function nodePath(details: ProjectDetails, id: number): string {
    const node = nodeOf(details, id);
    if (!node) return `#${id}`;
    const names = [node.name];
    for (const holder of ancestors(details, node.parent)) names.unshift(holder.name);
    return names.join('/');
}

/** Every node with its path, in path order, for pickers. */
export const nodeChoices = (details: ProjectDetails) =>
    details.geometry
        .map((node) => ({ id: node.id, path: nodePath(details, node.id), kind: node.kind }))
        .sort((a, b) => a.path.localeCompare(b.path));

export type Load = {
    section: 'elements' | 'excitations' | 'outputs';
    id: number;
    name: string;
    tags: string[];
    parent: number | null;
};

/** The elements, excitations and outputs in a node, for the tree. */
export function loadsIn(details: ProjectDetails, node: number): Load[] {
    const of = (
        section: Load['section'],
        list: { id: number; name: string; parent?: NodeRef | null; tags?: string[] }[]
    ) =>
        list
            .filter((entry) => entry.parent === node)
            .map(
                (entry): Load => ({
                    section,
                    id: entry.id,
                    name: entry.name,
                    tags: entry.tags ?? [],
                    parent: node
                })
            );
    return [
        ...of('elements', details.elements),
        ...of('excitations', details.excitations),
        ...of('outputs', details.outputs)
    ];
}
