import type {
    ExprInfo,
    ObjectInfo,
    PointExprInfo,
    PointString,
    ProjectDetails,
    ShapeExprInfo,
    ShapeString
} from '$lib/generated/editor/models';
import { constant } from '$lib/geometry';

export type ShapeType = ShapeString['type'];

export const shapeLabels: Record<ShapeType, string> = {
    box: 'Rectangle',
    polygon: 'Polygon',
    circle: 'Circle',
    ellipse: 'Ellipse',
    ring: 'Ring or arc'
};

type Info = { expression: string };

const point = (p: PointExprInfo): PointString => ({
    ...(p.x ? { x: p.x.expression } : {}),
    ...(p.y ? { y: p.y.expression } : {}),
    ...(p.z ? { z: p.z.expression } : {})
});

const optional = (info: Info | undefined) => (info ? info.expression : undefined);

/** The shape as a request gives it: its expressions. */
export function shapeSource(shape: ShapeExprInfo): ShapeString {
    switch (shape.type) {
        case 'box':
            return {
                type: 'box',
                min: point(shape.min),
                max: point(shape.max),
                rotation: optional(shape.rotation)
            };
        case 'polygon':
            return {
                type: 'polygon',
                points: shape.points.map(point),
                rotation: optional(shape.rotation)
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
                radii: { x: shape.radii.x.expression, z: shape.radii.z.expression },
                rotation: optional(shape.rotation)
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
    }
}

/**
 * The source with the field at `path` (as issues name it: `center.x`,
 * `points[2].z`, `rotation`) set to `expression`; an empty expression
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

const OPTIONAL = new Set(['rotation', 'start_angle', 'end_angle']);

const fmt = (value: number) => String(Number(value.toPrecision(6)));

/**
 * A new shape of `type` with the bounds `[x0, x1] × [z0, z1]`, in project
 * units: what the type picker turns a shape into.
 */
export function shapeIn(
    type: ShapeType,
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
        case 'circle':
            return { type, center, radius: fmt(r) };
        case 'ellipse':
            return { type, center, radii: { x: fmt(rx), z: fmt(rz) } };
        case 'ring':
            return { type, center, inner_radius: fmt(r / 2), outer_radius: fmt(r) };
    }
}

type XZ = [number, number];

/** A shape's outline in project units, angles in radians. */
export type Outline =
    | { kind: 'polygon'; points: XZ[] }
    | { kind: 'ellipse'; center: XZ; radii: XZ; angle: number }
    | {
          kind: 'ring';
          center: XZ;
          inner: number;
          outer: number;
          sector: { start: number; sweep: number } | null;
      };

export type Bounds = { x: [number, number]; z: [number, number] };

const TAU = 2 * Math.PI;
const radians = (degrees: number) => (degrees * Math.PI) / 180;
const value = (info: ExprInfo | undefined) => (info ? constant(info.value) : 0);

function xz(p: PointExprInfo): XZ | null {
    const x = value(p.x);
    const z = value(p.z);
    return x == null || z == null ? null : [x, z];
}

function rotate([x, z]: XZ, [px, pz]: XZ, angle: number): XZ {
    const [s, c] = [Math.sin(angle), Math.cos(angle)];
    const [dx, dz] = [x - px, z - pz];
    return [px + dx * c - dz * s, pz + dx * s + dz * c];
}

function centroid(points: XZ[]): XZ {
    let [twice, cx, cz] = [0, 0, 0];
    points.forEach(([ax, az], i) => {
        const [bx, bz] = points[(i + 1) % points.length];
        const cross = ax * bz - bx * az;
        twice += cross;
        cx += (ax + bx) * cross;
        cz += (az + bz) * cross;
    });
    return twice === 0 ? points[0] : [cx / (3 * twice), cz / (3 * twice)];
}

/** The 2D outline of a shape whose fields all have values, else `null`. */
export function outline(shape: ShapeExprInfo): Outline | null {
    const angle = 'rotation' in shape && shape.rotation ? value(shape.rotation) : 0;
    if (angle == null) return null;
    const turn = radians(angle);
    switch (shape.type) {
        case 'box': {
            const [min, max] = [xz(shape.min), xz(shape.max)];
            if (!min || !max) return null;
            const middle: XZ = [(min[0] + max[0]) / 2, (min[1] + max[1]) / 2];
            const corners: XZ[] = [min, [max[0], min[1]], max, [min[0], max[1]]];
            return { kind: 'polygon', points: corners.map((c) => rotate(c, middle, turn)) };
        }
        case 'polygon': {
            const points = shape.points.map(xz);
            if (points.some((p) => !p) || points.length < 3) return null;
            const pivot = centroid(points as XZ[]);
            return {
                kind: 'polygon',
                points: (points as XZ[]).map((p) => rotate(p, pivot, turn))
            };
        }
        case 'circle': {
            const [center, r] = [xz(shape.center), value(shape.radius)];
            if (!center || r == null) return null;
            return { kind: 'ellipse', center, radii: [r, r], angle: 0 };
        }
        case 'ellipse': {
            const [center, a, b] = [xz(shape.center), value(shape.radii.x), value(shape.radii.z)];
            if (!center || a == null || b == null) return null;
            return { kind: 'ellipse', center, radii: [a, b], angle: turn };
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
            return { kind: 'ring', center, inner, outer, sector };
        }
    }
}

function boundsOf(points: XZ[]): Bounds {
    const xs = points.map((p) => p[0]);
    const zs = points.map((p) => p[1]);
    return { x: [Math.min(...xs), Math.max(...xs)], z: [Math.min(...zs), Math.max(...zs)] };
}

/** The smallest axis-aligned box around an outline. */
export function outlineBounds(shape: Outline): Bounds {
    switch (shape.kind) {
        case 'polygon':
            return boundsOf(shape.points);
        case 'ellipse': {
            const [a, b] = shape.radii;
            const [s, c] = [Math.sin(shape.angle), Math.cos(shape.angle)];
            const hx = Math.hypot(a * c, b * s);
            const hz = Math.hypot(a * s, b * c);
            const [x, z] = shape.center;
            return { x: [x - hx, x + hx], z: [z - hz, z + hz] };
        }
        case 'ring': {
            const [x, z] = shape.center;
            const { inner, outer, sector } = shape;
            if (!sector) return { x: [x - outer, x + outer], z: [z - outer, z + outer] };
            const at = (r: number, angle: number): XZ => [
                x + r * Math.cos(angle),
                z + r * Math.sin(angle)
            ];
            const end = sector.start + sector.sweep;
            const points = [
                at(inner, sector.start),
                at(inner, end),
                at(outer, sector.start),
                at(outer, end)
            ];
            for (let quarter = 0; quarter < 4; quarter++) {
                const angle = (quarter * TAU) / 4;
                if ((((angle - sector.start) % TAU) + TAU) % TAU <= sector.sweep)
                    points.push(at(outer, angle));
            }
            return boundsOf(points);
        }
    }
}

/**
 * SVG path data for an outline, in project units with z up: the caller
 * flips z. Rings use the even-odd rule.
 */
export function outlinePath(shape: Outline): string {
    const f = (n: number) => Number(n.toPrecision(9));
    const pt = ([x, z]: XZ) => `${f(x)} ${f(-z)}`;
    switch (shape.kind) {
        case 'polygon':
            return `M ${shape.points.map(pt).join(' L ')} Z`;
        case 'ellipse': {
            // Two arcs; the rotation is the arcs' x-axis rotation, flipped with z.
            const [a, b] = shape.radii;
            const [cx, cz] = shape.center;
            const deg = (-shape.angle * 180) / Math.PI;
            const [dx, dz] = [a * Math.cos(shape.angle), a * Math.sin(shape.angle)];
            const p1 = pt([cx + dx, cz + dz]);
            const p2 = pt([cx - dx, cz - dz]);
            return `M ${p1} A ${f(a)} ${f(b)} ${f(deg)} 1 0 ${p2} A ${f(a)} ${f(b)} ${f(deg)} 1 0 ${p1} Z`;
        }
        case 'ring': {
            const { center, inner, outer, sector } = shape;
            const at = (r: number, angle: number): XZ => [
                center[0] + r * Math.cos(angle),
                center[1] + r * Math.sin(angle)
            ];
            const circle = (r: number) => {
                const [p1, p2] = [pt(at(r, 0)), pt(at(r, Math.PI))];
                return `M ${p1} A ${f(r)} ${f(r)} 0 1 0 ${p2} A ${f(r)} ${f(r)} 0 1 0 ${p1} Z`;
            };
            if (!sector) return inner > 0 ? `${circle(outer)} ${circle(inner)}` : circle(outer);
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

/** Enabled objects in the model's order (priority, then id): later ones win. */
export function drawOrder(details: ProjectDetails): ObjectInfo[] {
    return details.geometry
        .filter((object) => object.enabled)
        .sort((a, b) => a.priority - b.priority || a.id - b.id);
}

/**
 * The 2D extent as the model computes it: the objects' bounding box and
 * the padding, in project units. `null` without objects or values.
 */
export function extent2d(details: ProjectDetails): { box: Bounds; outer: Bounds } | null {
    const all = drawOrder(details).map((object) => outline(object.shape));
    if (!all.length || all.some((shape) => !shape)) return null;
    const boxes = (all as Outline[]).map(outlineBounds);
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

/** A short summary of a shape's size and place, for lists. */
export function shapeSummary(shape: ShapeExprInfo, unit: string): string {
    const form = outline(shape);
    if (!form) return 'invalid bounds';
    const b = outlineBounds(form);
    const n = (v: number) => String(Number(v.toPrecision(4)));
    return `${shapeLabels[shape.type].toLowerCase()} · ${n(b.x[1] - b.x[0])} × ${n(b.z[1] - b.z[0])} ${unit}`;
}
