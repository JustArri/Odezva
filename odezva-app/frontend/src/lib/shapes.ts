import type {
    ExprInfo,
    PointExprInfo,
    PointString,
    ProjectDetails,
    ShapeExprInfo,
    ShapeString,
    VertexExprInfo,
    VertexString
} from '$lib/generated/editor/models';
import {
    boundarySegments,
    pathLine,
    polygonLoops,
    traceLoops,
    loopsContain,
    type Corner
} from '$lib/contours';
import type { ObjectInfo } from '$lib/nodes';
import { constant } from '$lib/geometry';
import { boxEdge, edgeBevels } from '$lib/bevels';
import { apply, objectWorld, type Affine, type XZ } from '$lib/transform';
import { bodyBounds, bodyLeaves, drawnBodies } from '$lib/tree';
import { shownConductors } from '$lib/conductors';

export type ShapeType = ShapeString['type'];

/** The shapes of the x–z plane, which 2D projects take. */
export type PlaneShapeType = 'box' | 'polygon' | 'path' | 'circle' | 'ellipse' | 'ring';

export const planeShapeLabels: Record<PlaneShapeType, string> = {
    box: 'Rectangle',
    polygon: 'Polygon',
    path: 'Path (trace)',
    circle: 'Circle',
    ellipse: 'Ellipse',
    ring: 'Ring or arc'
};

export const shapeLabels: Record<ShapeType, string> = {
    ...planeShapeLabels,
    sphere: 'Sphere',
    ellipsoid: 'Ellipsoid',
    cylinder: 'Cylinder',
    extrusion: 'Extrusion',
    cone: 'Cone',
    torus: 'Torus',
    revolve: 'Revolve',
    tube: 'Tube',
    loft: 'Loft'
};

/** Whether a shape is a 3D solid, which the plane views do not draw. */
export const isSolid = (type: ShapeType) => !(type in planeShapeLabels);

type Info = { expression: string };

const point = (p: PointExprInfo): PointString => ({
    ...(p.x ? { x: p.x.expression } : {}),
    ...(p.y ? { y: p.y.expression } : {}),
    ...(p.z ? { z: p.z.expression } : {})
});

const optional = (info: Info | undefined | null) => (info ? info.expression : undefined);

/** A polygon's or a path's point as a request gives it. */
export const vertexSource = (v: VertexExprInfo): VertexString => ({
    ...point(v as PointExprInfo),
    ...(v.through ? { through: point(v.through) } : {}),
    ...(v.fillet ? { fillet: v.fillet.expression } : {}),
    ...(v.chamfer ? { chamfer: v.chamfer.expression } : {}),
    // A stretch's range, kept as written.
    ...(v.u
        ? {
              u: {
                  ...(v.u.from ? { from: v.u.from.expression } : {}),
                  ...(v.u.to ? { to: v.u.to.expression } : {}),
                  ...(v.u.segments != null ? { segments: v.u.segments } : {})
              }
          }
        : {})
});

/** The shape as a request gives it: its expressions. */
export function shapeSource(shape: ShapeExprInfo): ShapeString {
    switch (shape.type) {
        case 'box':
            return {
                type: 'box',
                min: point(shape.min),
                max: point(shape.max),
                ...(shape.bevels?.length
                    ? {
                          bevels: shape.bevels.map((bevel) => ({
                              edges: bevel.edges,
                              ...(bevel.fillet ? { fillet: bevel.fillet.expression } : {}),
                              ...(bevel.chamfer ? { chamfer: bevel.chamfer.expression } : {})
                          }))
                      }
                    : {})
            };
        case 'polygon':
            return {
                type: 'polygon',
                points: shape.points.map(vertexSource),
                ...(shape.holes?.length
                    ? { holes: shape.holes.map((hole) => hole.map(vertexSource)) }
                    : {})
            };
        case 'path':
            return {
                type: 'path',
                points: shape.points.map(vertexSource),
                width: shape.width.expression,
                ...(shape.ends && shape.ends !== 'round' ? { ends: shape.ends } : {})
            };
        case 'circle':
            return {
                type: 'circle',
                center: point(shape.center),
                radius: shape.radius.expression
            };
        case 'ellipse':
            return {
                type: 'ellipse',
                center: point(shape.center),
                radii: { x: shape.radii.x.expression, z: shape.radii.z.expression }
            };
        case 'ring':
            return {
                type: 'ring',
                center: point(shape.center),
                inner_radius: shape.inner_radius.expression,
                outer_radius: shape.outer_radius.expression,
                start_angle: optional(shape.start_angle),
                end_angle: optional(shape.end_angle)
            };
        case 'sphere':
            return { type: 'sphere', center: point(shape.center), radius: shape.radius.expression };
        case 'ellipsoid':
            return {
                type: 'ellipsoid',
                center: point(shape.center),
                radii: {
                    x: shape.radii.x.expression,
                    y: shape.radii.y.expression,
                    z: shape.radii.z.expression
                }
            };
        case 'cylinder':
            return {
                type: 'cylinder',
                start: point(shape.start),
                end: point(shape.end),
                radius: shape.radius.expression
            };
        case 'tube':
            return {
                type: 'tube',
                points: shape.points.map(vertexSource),
                radius: shape.radius.expression,
                ...(shape.ends && shape.ends !== 'round' ? { ends: shape.ends } : {})
            };
        case 'extrusion':
            return {
                type: 'extrusion',
                axis: shape.axis,
                from: shape.from.expression,
                to: shape.to.expression,
                profile: shapeSource(shape.profile),
                ...(shape.taper ? { taper: shape.taper.expression } : {})
            };
        case 'cone':
            return {
                type: 'cone',
                start: point(shape.start),
                end: point(shape.end),
                radius: shape.radius.expression,
                end_radius: shape.end_radius.expression
            };
        case 'torus':
            return {
                type: 'torus',
                center: point(shape.center),
                axis: shape.axis,
                radius: shape.radius.expression,
                tube_radius: shape.tube_radius.expression
            };
        case 'revolve':
            return {
                type: 'revolve',
                axis: shape.axis,
                ...(shape.origin ? { origin: point(shape.origin) } : {}),
                profile: shapeSource(shape.profile),
                start_angle: optional(shape.start_angle),
                end_angle: optional(shape.end_angle)
            };
        case 'loft':
            return {
                type: 'loft',
                axis: shape.axis,
                sections: shape.sections.map((section) => ({
                    at: section.at.expression,
                    profile: shapeSource(section.profile)
                })),
                ...(shape.twist ? { twist: shape.twist.expression } : {}),
                ...(shape.origin ? { origin: point(shape.origin) } : {})
            };
    }
}

/**
 * The source with the field at `path` (as issues name it: `center.x`,
 * `points[2].z`, `start_angle`) set to `expression`; an empty expression
 * removes an optional field.
 */
export function withField(shape: ShapeString, path: string, expression: string): ShapeString {
    const copy = JSON.parse(JSON.stringify(shape)) as Record<string, unknown>;
    const keys = path.replace(/\[(\d+)\]/g, '.$1').split('.');
    let target = copy as Record<string, unknown>;
    for (const key of keys.slice(0, -1)) target = target[key] as Record<string, unknown>;
    const last = keys[keys.length - 1];
    if (expression.trim() === '' && OPTIONAL.has(last)) delete target[last];
    else target[last] = expression;
    return copy as ShapeString;
}

const OPTIONAL = new Set([
    'start_angle',
    'end_angle',
    'fillet',
    'chamfer',
    'taper',
    'through',
    // A stretch's range: 0 to 1 when absent.
    'from',
    'to'
]);

const fmt = (value: number) => String(Number(value.toPrecision(6)));

/**
 * A new shape of `type` with the bounds `[x0, x1] × [z0, z1]`, in project
 * units: what the type picker turns a shape into.
 */
export function shapeIn(
    type: PlaneShapeType,
    [x0, x1]: [number, number],
    [z0, z1]: [number, number]
): ShapeString {
    const center = { x: fmt((x0 + x1) / 2), z: fmt((z0 + z1) / 2) };
    const rx = (x1 - x0) / 2;
    const rz = (z1 - z0) / 2;
    const r = Math.min(rx, rz);
    switch (type) {
        case 'box':
            return { type, min: { x: fmt(x0), z: fmt(z0) }, max: { x: fmt(x1), z: fmt(z1) } };
        case 'polygon':
            return {
                type,
                points: [
                    { x: fmt(x0), z: fmt(z0) },
                    { x: fmt(x1), z: fmt(z0) },
                    { x: center.x, z: fmt(z1) }
                ]
            };
        case 'path': {
            const z = center.z;
            return {
                type,
                points: [
                    { x: fmt(x0), z },
                    { x: fmt(x1), z }
                ],
                width: fmt(Math.max(rz, (x1 - x0) / 20))
            };
        }
        case 'circle':
            return { type, center, radius: fmt(r) };
        case 'ellipse':
            return { type, center, radii: { x: fmt(rx), z: fmt(rz) } };
        case 'ring':
            return { type, center, inner_radius: fmt(r / 2), outer_radius: fmt(r) };
    }
}

type Matrix = Affine['m'];

const IDENTITY_AXES: Matrix = [
    [1, 0],
    [0, 1]
];

/**
 * A shape's outline in project units, angles in radians. Ellipses are
 * `center + axes·(cos t, sin t)`, rings the same for radii between theirs,
 * so a transform keeps them exact.
 */
export type Outline =
    | { kind: 'polygon'; points: XZ[] }
    /** Loops filled by the nonzero rule: a polygon with arcs, bevels or holes, or a trace. */
    | { kind: 'loops'; loops: XZ[][] }
    | { kind: 'ellipse'; center: XZ; axes: Matrix }
    | {
          kind: 'ring';
          center: XZ;
          axes: Matrix;
          inner: number;
          outer: number;
          sector: { start: number; sweep: number } | null;
      };

export type Bounds = { x: [number, number]; z: [number, number] };

const TAU = 2 * Math.PI;
const radians = (degrees: number) => (degrees * Math.PI) / 180;
const value = (info: ExprInfo | undefined | null) => (info ? constant(info.value) : 0);

function xz(p: PointExprInfo): XZ | null {
    const x = value(p.x);
    const z = value(p.z);
    return x == null || z == null ? null : [x, z];
}

const times = (m: Matrix, [x, z]: XZ): XZ => [m[0][0] * x + m[0][1] * z, m[1][0] * x + m[1][1] * z];

const product = (a: Matrix, b: Matrix): Matrix => [
    [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
    [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]]
];

/**
 * The 2D outline of a shape whose fields all have values, else `null`; in
 * the shape's own frame, before any transform.
 */
export function outline(shape: ShapeExprInfo): Outline | null {
    switch (shape.type) {
        case 'box': {
            const [min, max] = [xz(shape.min), xz(shape.max)];
            if (!min || !max) return null;
            const corners: XZ[] = [min, [max[0], min[1]], max, [min[0], max[1]]];
            if (!shape.bevels?.length) return { kind: 'polygon', points: corners };
            const bevels = edgeBevels(
                shape.bevels.map((bevel) => ({
                    edges: bevel.edges,
                    fillet: bevel.fillet ? value(bevel.fillet) : null,
                    chamfer: bevel.chamfer ? value(bevel.chamfer) : null
                })),
                false
            );
            if (!bevels) return null;
            // The corners are the edges along y: z's side, then x's.
            const sides = [
                [0, 0],
                [1, 0],
                [1, 1],
                [0, 1]
            ];
            const points: Corner[] = corners.map((at, k) => {
                const bevel = bevels[boxEdge(1, sides[k][1], sides[k][0])];
                return {
                    at,
                    fillet: bevel?.fillet ? bevel.size : undefined,
                    chamfer: bevel && !bevel.fillet ? bevel.size : undefined
                };
            });
            return { kind: 'loops', loops: polygonLoops(points, []) };
        }
        case 'polygon': {
            const holes = shape.holes ?? [];
            const plain =
                !holes.length && shape.points.every((v) => !v.through && !v.fillet && !v.chamfer);
            if (plain) {
                const points = shape.points.map((v) => xz(v as PointExprInfo));
                if (points.some((p) => !p) || points.length < 3) return null;
                return { kind: 'polygon', points: points as XZ[] };
            }
            const outer = corners(shape.points);
            const inner = holes.map(corners);
            if (!outer || outer.length < 3 || inner.some((hole) => !hole || hole.length < 3))
                return null;
            return { kind: 'loops', loops: polygonLoops(outer, inner as Corner[][]) };
        }
        case 'path': {
            const line = corners(shape.points);
            const width = value(shape.width);
            if (!line || line.length < 2 || width == null || width <= 0) return null;
            return {
                kind: 'loops',
                loops: traceLoops(pathLine(line), width / 2, shape.ends === 'flat')
            };
        }
        case 'circle': {
            const [center, r] = [xz(shape.center), value(shape.radius)];
            if (!center || r == null) return null;
            return {
                kind: 'ellipse',
                center,
                axes: [
                    [r, 0],
                    [0, r]
                ]
            };
        }
        case 'ellipse': {
            const [center, a, b] = [xz(shape.center), value(shape.radii.x), value(shape.radii.z)];
            if (!center || a == null || b == null) return null;
            return {
                kind: 'ellipse',
                center,
                axes: [
                    [a, 0],
                    [0, b]
                ]
            };
        }
        case 'ring': {
            const center = xz(shape.center);
            const [inner, outer] = [value(shape.inner_radius), value(shape.outer_radius)];
            if (!center || inner == null || outer == null) return null;
            let sector = null;
            if (shape.start_angle && shape.end_angle) {
                const [start, end] = [value(shape.start_angle), value(shape.end_angle)];
                if (start == null || end == null) return null;
                const delta = radians(end - start);
                const sweep = ((delta % TAU) + TAU) % TAU;
                const full = Math.abs(delta) >= TAU - 1e-12 || sweep <= 1e-12;
                if (!full) sector = { start: ((radians(start) % TAU) + TAU) % TAU, sweep };
            }
            return { kind: 'ring', center, axes: IDENTITY_AXES, inner, outer, sector };
        }
        case 'sphere':
        case 'ellipsoid':
        case 'cylinder':
        case 'extrusion':
        case 'cone':
        case 'torus':
        case 'revolve':
        case 'tube':
        case 'loft':
            return null;
    }
}

/** Points with what they carry, as values; `null` while one has none. */
function corners(points: VertexExprInfo[]): Corner[] | null {
    const out: Corner[] = [];
    for (const v of points) {
        const at = xz(v as PointExprInfo);
        const through = v.through ? xz(v.through) : undefined;
        const fillet = v.fillet ? value(v.fillet) : undefined;
        const chamfer = v.chamfer ? value(v.chamfer) : undefined;
        if (!at || through === null || fillet === null || chamfer === null) return null;
        out.push({ at, through, fillet, chamfer });
    }
    return out;
}

/** The outline moved by `map`. */
export function placed(shape: Outline, map: Affine): Outline {
    switch (shape.kind) {
        case 'polygon':
            return { kind: 'polygon', points: shape.points.map((p) => apply(map, p)) };
        case 'loops':
            return {
                kind: 'loops',
                loops: shape.loops.map((loop) => loop.map((p) => apply(map, p)))
            };
        case 'ellipse':
        case 'ring':
            return { ...shape, center: apply(map, shape.center), axes: product(map.m, shape.axes) };
    }
}

function boundsOf(points: XZ[]): Bounds {
    const xs = points.map((p) => p[0]);
    const zs = points.map((p) => p[1]);
    return { x: [Math.min(...xs), Math.max(...xs)], z: [Math.min(...zs), Math.max(...zs)] };
}

/** Whether an outline holds a point, its edge included. */
export function outlineContains(shape: Outline, [x, z]: XZ): boolean {
    if (shape.kind === 'loops') return loopsContain(shape.loops, [x, z]);
    if (shape.kind === 'polygon') {
        let inside = false;
        const points = shape.points;
        for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
            const [xi, zi] = points[i];
            const [xj, zj] = points[j];
            if (zi > z !== zj > z && x < ((xj - xi) * (z - zi)) / (zj - zi) + xi) inside = !inside;
        }
        return inside;
    }
    const [[a, b], [c, d]] = shape.axes;
    const det = a * d - b * c;
    if (!det) return false;
    const [dx, dz] = [x - shape.center[0], z - shape.center[1]];
    const local: XZ = [(d * dx - b * dz) / det, (a * dz - c * dx) / det];
    const r = Math.hypot(local[0], local[1]);
    if (shape.kind === 'ellipse') return r <= 1 + 1e-12;
    if (r < shape.inner - 1e-12 || r > shape.outer + 1e-12) return false;
    if (!shape.sector) return true;
    const angle = (Math.atan2(local[1], local[0]) + TAU) % TAU;
    return (angle - shape.sector.start + TAU) % TAU <= shape.sector.sweep + 1e-12;
}

/** The smallest axis-aligned box around an outline. */
export function outlineBounds(shape: Outline): Bounds {
    switch (shape.kind) {
        case 'polygon':
            return boundsOf(shape.points);
        case 'loops':
            return boundsOf(shape.loops.flat());
        case 'ellipse':
        case 'ring': {
            const [x, z] = shape.center;
            const r = shape.kind === 'ring' ? shape.outer : 1;
            const hx = r * Math.hypot(shape.axes[0][0], shape.axes[0][1]);
            const hz = r * Math.hypot(shape.axes[1][0], shape.axes[1][1]);
            if (shape.kind === 'ellipse' || !shape.sector)
                return { x: [x - hx, x + hx], z: [z - hz, z + hz] };
            const { inner, outer, sector, axes } = shape;
            const at = (radius: number, angle: number): XZ => {
                const [dx, dz] = times(axes, [radius * Math.cos(angle), radius * Math.sin(angle)]);
                return [x + dx, z + dz];
            };
            const end = sector.start + sector.sweep;
            const points = [
                at(inner, sector.start),
                at(inner, end),
                at(outer, sector.start),
                at(outer, end)
            ];
            // The outer arc's extremes along x and z, where the sector holds them.
            for (const row of axes) {
                const peak = Math.atan2(row[1], row[0]);
                for (const angle of [peak, peak + Math.PI]) {
                    if ((((angle - sector.start) % TAU) + TAU) % TAU <= sector.sweep)
                        points.push(at(outer, angle));
                }
            }
            return boundsOf(points);
        }
    }
}

/**
 * SVG path data for an outline in its own frame (`outline` gives it), in
 * project units with z negated: the caller flips z and places it with
 * `svgMatrix`. Fill by the nonzero rule: loops turn so that it holds
 * their holes.
 */
export function outlinePath(shape: Outline): string {
    const f = (n: number) => Number(n.toPrecision(9));
    const pt = ([x, z]: XZ) => `${f(x)} ${f(-z)}`;
    switch (shape.kind) {
        case 'polygon':
            return `M ${shape.points.map(pt).join(' L ')} Z`;
        case 'loops':
            return shape.loops.map((loop) => `M ${loop.map(pt).join(' L ')} Z`).join(' ');
        case 'ellipse': {
            const [a, b] = [shape.axes[0][0], shape.axes[1][1]];
            const [cx, cz] = shape.center;
            const p1 = pt([cx + a, cz]);
            const p2 = pt([cx - a, cz]);
            return `M ${p1} A ${f(a)} ${f(b)} 0 1 0 ${p2} A ${f(a)} ${f(b)} 0 1 0 ${p1} Z`;
        }
        case 'ring': {
            const { center, inner, outer, sector } = shape;
            const at = (r: number, angle: number): XZ => [
                center[0] + r * Math.cos(angle),
                center[1] + r * Math.sin(angle)
            ];
            // The inner circle turns the other way, so the nonzero rule
            // leaves it out.
            const circle = (r: number, back = 0) => {
                const [p1, p2] = [pt(at(r, 0)), pt(at(r, Math.PI))];
                return `M ${p1} A ${f(r)} ${f(r)} 0 1 ${back} ${p2} A ${f(r)} ${f(r)} 0 1 ${back} ${p1} Z`;
            };
            if (!sector) return inner > 0 ? `${circle(outer)} ${circle(inner, 1)}` : circle(outer);
            const { start, sweep } = sector;
            const end = start + sweep;
            const large = sweep > Math.PI ? 1 : 0;
            // Counterclockwise with z up is clockwise on screen: sweep flag 0.
            const outerArc = `M ${pt(at(outer, start))} A ${f(outer)} ${f(outer)} 0 ${large} 0 ${pt(at(outer, end))}`;
            if (inner <= 0) return `${outerArc} L ${pt(center)} Z`;
            return `${outerArc} L ${pt(at(inner, end))} A ${f(inner)} ${f(inner)} 0 ${large} 1 ${pt(at(inner, start))} Z`;
        }
    }
}

/** An outline's edges as loops of points, its curves in short chords. */
export function outlineLoops(shape: Outline): XZ[][] {
    switch (shape.kind) {
        case 'polygon':
            return [shape.points];
        case 'loops':
            return shape.loops;
        case 'ellipse':
        case 'ring': {
            const { center, axes } = shape;
            const at = (r: number, t: number): XZ => {
                const [dx, dz] = times(axes, [r * Math.cos(t), r * Math.sin(t)]);
                return [center[0] + dx, center[1] + dz];
            };
            const arc = (r: number, start: number, sweep: number) =>
                Array.from({ length: 65 }, (_, k) => at(r, start + (sweep * k) / 64));
            if (shape.kind === 'ellipse') return [arc(1, 0, TAU).slice(0, -1)];
            const { inner, outer, sector } = shape;
            if (!sector) {
                const loops = [arc(outer, 0, TAU).slice(0, -1)];
                if (inner > 0) loops.push(arc(inner, 0, TAU).slice(0, -1));
                return loops;
            }
            const back = inner > 0 ? arc(inner, sector.start, sector.sweep).reverse() : [center];
            return [[...arc(outer, sector.start, sector.sweep), ...back]];
        }
    }
}

/**
 * SVG path data for the edges to stroke when they are not `outlinePath`'s:
 * a trace's parts overlap, and only their union's boundary is drawn.
 */
export function outlineEdges(shape: Outline): string | null {
    if (shape.kind !== 'loops' || shape.loops.length < 2) return null;
    const f = (n: number) => Number(n.toPrecision(9));
    const pt = ([x, z]: XZ) => `${f(x)} ${f(-z)}`;
    return boundarySegments(shape.loops)
        .map(([a, b]) => `M ${pt(a)} L ${pt(b)}`)
        .join(' ');
}

/** An object's outline where it is, after its and its groups' transforms. */
export function worldOutline(details: ProjectDetails, object: ObjectInfo): Outline | null {
    const form = outline(object.shape);
    const map = objectWorld(details, object);
    return form && map && placed(form, map);
}

/**
 * The objects the model fills with, in its order, the tree's: later ones
 * win. Booleans' operands count, each where it is.
 */
export function drawOrder(details: ProjectDetails): ObjectInfo[] {
    return drawnBodies(details).flatMap(({ body }) => bodyLeaves(body));
}

/**
 * The 2D extent as the model computes it: the objects' bounding box and
 * the padding, in project units. `null` without objects or values.
 */
export function extent2d(details: ProjectDetails): { box: Bounds; outer: Bounds } | null {
    const all = drawnBodies(details).map(({ body }) => bodyBounds(details, body));
    if (all.some((bounds) => !bounds)) return null;
    const boxes = all as Bounds[];
    // Sheets bound the domain too.
    for (const points of shownConductors(details).flatMap((entry) => entry.pieces))
        boxes.push({
            x: [Math.min(...points.map((p) => p[0])), Math.max(...points.map((p) => p[0]))],
            z: [Math.min(...points.map((p) => p[2])), Math.max(...points.map((p) => p[2]))]
        });
    if (!boxes.length) return null;
    const box: Bounds = {
        x: [Math.min(...boxes.map((b) => b.x[0])), Math.max(...boxes.map((b) => b.x[1]))],
        z: [Math.min(...boxes.map((b) => b.z[0])), Math.max(...boxes.map((b) => b.z[1]))]
    };
    const pad = details.domain.padding;
    const p = (info: ExprInfo | undefined) => (info ? (constant(info.value) ?? 0) : 0);
    return {
        box,
        outer: {
            x: [box.x[0] - p(pad.x_min), box.x[1] + p(pad.x_max)],
            z: [box.z[0] - p(pad.z_min), box.z[1] + p(pad.z_max)]
        }
    };
}

/** A short summary of an object's shape and size where it is, for lists. */
export function shapeSummary(details: ProjectDetails, object: ObjectInfo, unit: string): string {
    const shape = object.shape;
    const form = worldOutline(details, object);
    if (!form) return 'invalid bounds';
    const b = outlineBounds(form);
    const n = (v: number) => String(Number(v.toPrecision(4)));
    return `${shapeLabels[shape.type].toLowerCase()} · ${n(b.x[1] - b.x[0])} × ${n(b.z[1] - b.z[0])} ${unit}`;
}

/** A polygon's points as text: one `x, z` per line, as expressions. */
export function formatPoints(points: PointString[]): string {
    return points.map((point) => `${point.x ?? ''}, ${point.z ?? ''}`).join('\n');
}

/** Splits at commas outside parentheses, so `max(a, b), 2` is two values. */
function splitCommas(line: string): string[] {
    const parts: string[] = [];
    let depth = 0;
    let start = 0;
    for (let i = 0; i < line.length; i++) {
        const c = line[i];
        if (c === '(' || c === '[') depth++;
        else if (c === ')' || c === ']') depth--;
        else if (c === ',' && depth === 0) {
            parts.push(line.slice(start, i));
            start = i + 1;
        }
    }
    parts.push(line.slice(start));
    return parts;
}

function pairOf(line: string): string[] {
    if (line.includes('\t')) return line.split('\t');
    if (line.includes(';')) return line.split(';');
    const parts = splitCommas(line);
    return parts.length > 1 ? parts : line.trim().split(/\s+/);
}

/**
 * Points from pasted text: one point per line, `x` and `z` separated by a
 * tab, a semicolon, a comma or spaces (values with spaces need one of the
 * others); or a JSON array of `[x, z]` pairs or `{ "x", "z" }` objects.
 * Empty lines, `#` comments and an `x, z` header are skipped. Throws with
 * what is wrong.
 */
export function parsePoints(text: string): PointString[] {
    const trimmed = text.trim();
    let points: PointString[];
    if (trimmed.startsWith('[')) {
        let data: unknown;
        try {
            data = JSON.parse(trimmed);
        } catch {
            throw new Error('the text starts with [ but is not valid JSON');
        }
        if (!Array.isArray(data)) throw new Error('the JSON is not an array of points');
        points = data.map((entry, index) => {
            const [x, z] = Array.isArray(entry)
                ? entry
                : entry && typeof entry === 'object'
                  ? [(entry as { x?: unknown }).x, (entry as { z?: unknown }).z]
                  : [];
            const ok = (v: unknown) => typeof v === 'number' || typeof v === 'string';
            if (!ok(x) || !ok(z) || (Array.isArray(entry) && entry.length !== 2))
                throw new Error(`point ${index} needs an x and a z`);
            return { x: String(x), z: String(z) };
        });
    } else {
        points = [];
        trimmed.split(/\r?\n/).forEach((raw, index) => {
            const line = raw.replace(/#.*$/, '').trim();
            if (!line || /^x\s*[,;\t ]\s*z$/i.test(line)) return;
            const values = pairOf(line).map((value) => value.trim());
            if (values.length !== 2 || values.some((value) => !value))
                throw new Error(`line ${index + 1} needs two values, x and z: '${raw.trim()}'`);
            points.push({ x: values[0], z: values[1] });
        });
    }
    if (points.length < 3)
        throw new Error(`a polygon needs at least 3 points, not ${points.length}`);
    return points;
}

/** The solids a 3D object can be turned into from the form. */
export const solidTypes = [
    'box',
    'sphere',
    'ellipsoid',
    'cylinder',
    'cone',
    'torus',
    'tube'
] as const satisfies ShapeType[];
export type SolidType = (typeof solidTypes)[number];

/** A solid of `type` filling the box from `min` to `max`, its axis along z. */
export function solidIn(
    type: SolidType,
    [x0, y0, z0]: [number, number, number],
    [x1, y1, z1]: [number, number, number]
): ShapeString {
    const [cx, cy, cz] = [(x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2];
    const [hx, hy, hz] = [(x1 - x0) / 2, (y1 - y0) / 2, (z1 - z0) / 2];
    const across = Math.min(hx, hy);
    const at = (x: number, y: number, z: number) => ({ x: fmt(x), y: fmt(y), z: fmt(z) });
    switch (type) {
        case 'box':
            return { type, min: at(x0, y0, z0), max: at(x1, y1, z1) };
        case 'sphere':
            return { type, center: at(cx, cy, cz), radius: fmt(Math.min(hx, hy, hz)) };
        case 'ellipsoid':
            return { type, center: at(cx, cy, cz), radii: { x: fmt(hx), y: fmt(hy), z: fmt(hz) } };
        case 'cylinder':
            return { type, start: at(cx, cy, z0), end: at(cx, cy, z1), radius: fmt(across) };
        case 'cone':
            return {
                type,
                start: at(cx, cy, z0),
                end: at(cx, cy, z1),
                radius: fmt(across),
                end_radius: fmt(across / 2)
            };
        case 'tube':
            return {
                type,
                points: [at(cx, cy, z0), at(cx, cy, z1)],
                radius: fmt(across),
                ends: 'flat'
            };
        case 'torus': {
            const tube = Math.min(across / 3, hz);
            return {
                type,
                center: at(cx, cy, cz),
                axis: 'z',
                radius: fmt(across - tube),
                tube_radius: fmt(tube)
            };
        }
    }
}
