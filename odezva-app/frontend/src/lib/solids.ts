import type {
    Axis,
    ExprInfo,
    NodeInfo,
    Operation,
    PointExprInfo,
    ProjectDetails,
    ShapeExprInfo,
    TransformExprInfo,
    VertexExprInfo
} from '$lib/generated/editor/models';
import { wrapReach, type BooleanInfo, type ObjectInfo, type WrapInfo } from '$lib/nodes';
import type { LoftInfo } from '$lib/swept';
import { constant } from '$lib/geometry';
import { outline, outlineBounds, shapeLabels, type Outline } from '$lib/shapes';
import { isPlaced, nodeHolders } from '$lib/transform';
import { edgeBevels, type EdgeBevel } from '$lib/bevels';
import { lineBounds, tubeLine, type LinePoint, type TubeLine } from '$lib/tube';

const TAU = 2 * Math.PI;
import { drawnBodies, leafWorld3, type Body } from '$lib/tree';
import { boardOutlines, shownConductors } from '$lib/conductors';
import { meshBoxes } from '$lib/meshes';

export type Vec3 = [number, number, number];

/** An affine map of space in project units: `p ↦ m·p + o`, `m` as rows. */
export type Affine3 = { m: [Vec3, Vec3, Vec3]; o: Vec3 };

export const IDENTITY3: Affine3 = {
    m: [
        [1, 0, 0],
        [0, 1, 0],
        [0, 0, 1]
    ],
    o: [0, 0, 0]
};

const times = (m: Affine3['m'], p: Vec3): Vec3 =>
    m.map((row) => row[0] * p[0] + row[1] * p[1] + row[2] * p[2]) as Vec3;

export function apply3(map: Affine3, p: Vec3): Vec3 {
    const q = times(map.m, p);
    return [q[0] + map.o[0], q[1] + map.o[1], q[2] + map.o[2]];
}

/** `outer` after `inner`. */
export function compose3(outer: Affine3, inner: Affine3): Affine3 {
    const m = outer.m.map((row) =>
        [0, 1, 2].map(
            (col) => row[0] * inner.m[0][col] + row[1] * inner.m[1][col] + row[2] * inner.m[2][col]
        )
    ) as Affine3['m'];
    return { m, o: apply3(outer, inner.o) };
}

const value = (info: ExprInfo | undefined | null, fallback: number) =>
    info ? constant(info.value) : fallback;

function vec(p: PointExprInfo | undefined | null, fallback: number): Vec3 | null {
    const xyz = [value(p?.x, fallback), value(p?.y, fallback), value(p?.z, fallback)];
    return xyz.some((v) => v == null) ? null : (xyz as Vec3);
}

/**
 * A stored transform's map, as the model computes it: scale and rotate
 * about the origin, then translate. Rotations turn about `axis` (y when
 * absent): +x towards +z about y, +x towards +y about z, +y towards +z
 * about x. `null` while a field has no value.
 */
export function transform3(transform: TransformExprInfo | undefined): Affine3 | null {
    const t = transform ?? {};
    const translate = vec(t.translate, 0);
    const origin = vec(t.origin, 0);
    const scale = vec(t.scale, 1);
    const degrees = value(t.rotate, 0);
    if (!translate || !origin || !scale || degrees == null) return null;
    const angle = (degrees * Math.PI) / 180;
    const [s, c] = [Math.sin(angle), Math.cos(angle)];
    const rotation: Affine3['m'] = {
        y: [
            [c, 0, -s],
            [0, 1, 0],
            [s, 0, c]
        ] as Affine3['m'],
        z: [
            [c, -s, 0],
            [s, c, 0],
            [0, 0, 1]
        ] as Affine3['m'],
        x: [
            [1, 0, 0],
            [0, c, -s],
            [0, s, c]
        ] as Affine3['m']
    }[t.axis ?? 'y'];
    const m = rotation.map((row) => row.map((entry, col) => entry * scale[col])) as Affine3['m'];
    const turned = times(m, origin);
    return {
        m,
        o: [0, 1, 2].map((i) => translate[i] + origin[i] - turned[i]) as Vec3
    };
}

/** A node's map to its holder's frame: its placement, or its transform. */
export function ownMap3(node: Pick<NodeInfo, 'transform' | 'place' | 'top_level' | 'placed_map'>) {
    if (!isPlaced(node)) return transform3(node.transform);
    const placed = node.placed_map;
    return placed ? ({ m: placed.matrix, o: placed.offset } as Affine3) : null;
}

/** Where a node's own frame is: its own map, then those of the nodes it is in. */
export function nodeWorld3(details: ProjectDetails, node: NodeInfo): Affine3 | null {
    let world = ownMap3(node);
    for (const holder of nodeHolders(details, node)) {
        const map = ownMap3(holder);
        if (!world || !map) return null;
        world = compose3(map, world);
    }
    return world;
}

/** Where an object's shape is: its own map, then its groups'. */
export const objectWorld3 = (details: ProjectDetails, object: ObjectInfo) =>
    nodeWorld3(details, object);

/** The plane axes of an extrusion's profile, read as its x and z. */
export const profileAxes: Record<Axis, [Axis, Axis]> = {
    x: ['y', 'z'],
    y: ['x', 'z'],
    z: ['x', 'y']
};

export const axisIndex: Record<Axis, number> = { x: 0, y: 1, z: 2 };

/** A 3D shape in its own frame, in project units. */
export type Solid =
    /** `bevels` by edge number (see `bevels.ts`), empty when it has none. */
    | { kind: 'box'; min: Vec3; max: Vec3; bevels: (EdgeBevel | null)[] }
    /** Radii at the start and the end; inner ones of 0 leave it solid there. */
    | { kind: 'cone'; start: Vec3; end: Vec3; radii: [number, number] }
    | { kind: 'torus'; center: Vec3; axis: Axis; radius: number; tube: number }
    /**
     * `profile` in (x, z) = (the first other axis, `axis`), absolute: its x
     * is the origin's plus the distance from the axis. `sector` turns the
     * first other axis towards the second, in radians.
     */
    | {
          kind: 'revolve';
          axis: Axis;
          origin: Vec3;
          profile: Outline;
          sector: { start: number; sweep: number } | null;
      }
    | { kind: 'ellipsoid'; center: Vec3; radii: Vec3 }
    | { kind: 'cylinder'; start: Vec3; end: Vec3; radius: number }
    | { kind: 'tube'; line: TubeLine; radius: number; flat: boolean }
    | {
          kind: 'extrusion';
          axis: Axis;
          from: number;
          to: number;
          profile: Outline;
          /** How far the sides move in per unit along the axis: tan of the taper. */
          taper: number;
      };

/** The axes a revolve's profile gives, read as its x and z. */
export const revolveAxes = (axis: Axis): [Axis, Axis] => [profileAxes[axis][0], axis];

/** A profile box's edge names in its own axes `plane`, as a plane shape's. */
function planeEdgeNames(names: string[], [a, b]: [Axis, Axis]): string[] {
    return names.map((name) =>
        name
            .split('·')
            .map((part) => {
                const [axis, side] = part.trim().split('_');
                return axis === a ? `x_${side}` : axis === b ? `z_${side}` : part;
            })
            .join('·')
    );
}

/** The profile's points moved to x and z, so the plane outline reads it. */
function flatProfile(profile: ShapeExprInfo, [a, b]: [Axis, Axis]): ShapeExprInfo {
    const plane = (p: PointExprInfo): PointExprInfo => ({ x: p[a], z: p[b] });
    const vertex = (v: VertexExprInfo): VertexExprInfo => ({
        ...v,
        ...plane(v as PointExprInfo),
        y: undefined,
        through: v.through ? plane(v.through) : v.through
    });
    switch (profile.type) {
        case 'box':
            return {
                ...profile,
                min: plane(profile.min),
                max: plane(profile.max),
                bevels: profile.bevels?.map((bevel) => ({
                    ...bevel,
                    edges: planeEdgeNames(bevel.edges, [a, b])
                }))
            };
        case 'polygon':
            return {
                ...profile,
                points: profile.points.map(vertex),
                holes: profile.holes?.map((hole) => hole.map(vertex))
            };
        case 'path':
            return { ...profile, points: profile.points.map(vertex) };
        case 'circle':
        case 'ellipse':
        case 'ring':
            return { ...profile, center: plane(profile.center) };
        default:
            return profile;
    }
}

/** A 3D shape whose fields all have values, else `null`. */
export function solid(shape: ShapeExprInfo): Solid | null {
    switch (shape.type) {
        case 'box': {
            const [min, max] = [vec(shape.min, 0), vec(shape.max, 0)];
            const bevels = shape.bevels?.length
                ? edgeBevels(
                      shape.bevels.map((bevel) => ({
                          edges: bevel.edges,
                          fillet: bevel.fillet ? value(bevel.fillet, 0) : null,
                          chamfer: bevel.chamfer ? value(bevel.chamfer, 0) : null
                      })),
                      true
                  )
                : [];
            return min && max && bevels ? { kind: 'box', min, max, bevels } : null;
        }
        case 'cone': {
            const [start, end] = [vec(shape.start, 0), vec(shape.end, 0)];
            const [r0, r1] = [value(shape.radius, 0), value(shape.end_radius, 0)];
            if (!start || !end || r0 == null || r1 == null) return null;
            return { kind: 'cone', start, end, radii: [r0, r1] };
        }
        case 'torus': {
            const center = vec(shape.center, 0);
            const [radius, tube] = [value(shape.radius, 0), value(shape.tube_radius, 0)];
            if (!center || radius == null || tube == null) return null;
            return { kind: 'torus', center, axis: shape.axis, radius, tube };
        }
        case 'revolve': {
            const origin = vec(shape.origin, 0);
            const profile = outline(flatProfile(shape.profile, revolveAxes(shape.axis)));
            if (!origin || !profile) return null;
            let sector = null;
            if (shape.start_angle && shape.end_angle) {
                const [start, end] = [value(shape.start_angle, 0), value(shape.end_angle, 0)];
                if (start == null || end == null) return null;
                const delta = ((end - start) * Math.PI) / 180;
                const sweep = ((delta % TAU) + TAU) % TAU;
                if (Math.abs(delta) < TAU - 1e-12 && sweep > 1e-12)
                    sector = { start: ((((start * Math.PI) / 180) % TAU) + TAU) % TAU, sweep };
            }
            return { kind: 'revolve', axis: shape.axis, origin, profile, sector };
        }
        case 'sphere': {
            const [center, r] = [vec(shape.center, 0), value(shape.radius, 0)];
            return center && r != null ? { kind: 'ellipsoid', center, radii: [r, r, r] } : null;
        }
        case 'ellipsoid': {
            const center = vec(shape.center, 0);
            const radii = vec(shape.radii as PointExprInfo, 0);
            return center && radii ? { kind: 'ellipsoid', center, radii } : null;
        }
        case 'cylinder': {
            const [start, end] = [vec(shape.start, 0), vec(shape.end, 0)];
            const radius = value(shape.radius, 0);
            if (!start || !end || radius == null) return null;
            return { kind: 'cylinder', start, end, radius };
        }
        case 'tube': {
            const radius = value(shape.radius, 0);
            const points = shape.points.map((p) => {
                const at = vec(p as PointExprInfo, 0);
                const through = p.through ? vec(p.through, 0) : undefined;
                const fillet = p.fillet ? value(p.fillet, 0) : undefined;
                if (!at || through === null || fillet === null) return null;
                return { at, through, fillet };
            });
            if (radius == null || radius <= 0 || points.some((p) => !p)) return null;
            const line = tubeLine(points as LinePoint[]);
            if (!line) return null;
            return { kind: 'tube', line, radius, flat: shape.ends === 'flat' && !line.closed };
        }
        case 'extrusion': {
            const [from, to] = [value(shape.from, 0), value(shape.to, 0)];
            const profile = outline(flatProfile(shape.profile, profileAxes[shape.axis]));
            const degrees = value(shape.taper, 0);
            if (from == null || to == null || !profile || degrees == null) return null;
            const taper = Math.tan((degrees * Math.PI) / 180);
            return { kind: 'extrusion', axis: shape.axis, from, to, profile, taper };
        }
        default:
            return null;
    }
}

export type Box3 = { min: Vec3; max: Vec3 };

/** The smallest axis-aligned box around a solid, in its own frame. */
export function solidBounds(shape: Solid): Box3 {
    switch (shape.kind) {
        case 'box':
            return { min: shape.min, max: shape.max };
        case 'cone': {
            const { start, end, radii } = shape;
            const d = [0, 1, 2].map((i) => end[i] - start[i]);
            const length = Math.hypot(d[0], d[1], d[2]) || 1;
            const reach = (r: number, i: number) =>
                r * Math.sqrt(Math.max(0, 1 - (d[i] / length) ** 2));
            return {
                min: [0, 1, 2].map((i) =>
                    Math.min(start[i] - reach(radii[0], i), end[i] - reach(radii[1], i))
                ) as Vec3,
                max: [0, 1, 2].map((i) =>
                    Math.max(start[i] + reach(radii[0], i), end[i] + reach(radii[1], i))
                ) as Vec3
            };
        }
        case 'torus': {
            const w = axisIndex[shape.axis];
            const reach = [0, 1, 2].map((i) => (i === w ? shape.tube : shape.radius + shape.tube));
            return {
                min: shape.center.map((c, i) => c - reach[i]) as Vec3,
                max: shape.center.map((c, i) => c + reach[i]) as Vec3
            };
        }
        case 'revolve': {
            const [u, v] = profileAxes[shape.axis].map((axis) => axisIndex[axis]);
            const w = axisIndex[shape.axis];
            const flat = outlineBounds(shape.profile);
            const near = Math.max(flat.x[0] - shape.origin[u], 0);
            const far = flat.x[1] - shape.origin[u];
            const { start, sweep } = shape.sector ?? { start: 0, sweep: TAU };
            const angles = [start, start + sweep];
            for (let k = 0; k < 4; k++) {
                const angle = (k * Math.PI) / 2;
                if ((((angle - start) % TAU) + TAU) % TAU <= sweep) angles.push(angle);
            }
            const points = angles.flatMap((t) =>
                [near, far].map((r) => [r * Math.cos(t), r * Math.sin(t)])
            );
            const min: Vec3 = [0, 0, 0];
            const max: Vec3 = [0, 0, 0];
            min[u] = shape.origin[u] + Math.min(...points.map((p) => p[0]));
            max[u] = shape.origin[u] + Math.max(...points.map((p) => p[0]));
            min[v] = shape.origin[v] + Math.min(...points.map((p) => p[1]));
            max[v] = shape.origin[v] + Math.max(...points.map((p) => p[1]));
            [min[w], max[w]] = flat.z;
            return { min, max };
        }
        case 'ellipsoid': {
            const { center: c, radii: r } = shape;
            return {
                min: [c[0] - r[0], c[1] - r[1], c[2] - r[2]],
                max: [c[0] + r[0], c[1] + r[1], c[2] + r[2]]
            };
        }
        case 'cylinder': {
            const { start, end, radius } = shape;
            const d = [0, 1, 2].map((i) => end[i] - start[i]);
            const length = Math.hypot(d[0], d[1], d[2]) || 1;
            // A disk of the radius normal to the axis reaches r·√(1 − dᵢ²).
            const reach = d.map((v) => radius * Math.sqrt(Math.max(0, 1 - (v / length) ** 2)));
            return {
                min: [0, 1, 2].map((i) => Math.min(start[i], end[i]) - reach[i]) as Vec3,
                max: [0, 1, 2].map((i) => Math.max(start[i], end[i]) + reach[i]) as Vec3
            };
        }
        case 'tube': {
            const { min, max } = lineBounds(shape.line);
            return {
                min: min.map((v) => v - shape.radius) as Vec3,
                max: max.map((v) => v + shape.radius) as Vec3
            };
        }
        case 'extrusion': {
            const flat = outlineBounds(shape.profile);
            const [a, b] = profileAxes[shape.axis].map((axis) => axisIndex[axis]);
            const min: Vec3 = [0, 0, 0];
            const max: Vec3 = [0, 0, 0];
            min[axisIndex[shape.axis]] = shape.from;
            max[axisIndex[shape.axis]] = shape.to;
            // A side leaning out reaches past the profile at the far end.
            const grow = Math.max(0, -(shape.to - shape.from) * shape.taper);
            [min[a], max[a]] = [flat.x[0] - grow, flat.x[1] + grow];
            [min[b], max[b]] = [flat.z[0] - grow, flat.z[1] + grow];
            return { min, max };
        }
    }
}

/** The box around `box` after `map`, from its eight corners. */
export function placedBounds(box: Box3, map: Affine3): Box3 {
    const corners = [0, 1, 2, 3, 4, 5, 6, 7].map((k) =>
        apply3(map, [0, 1, 2].map((i) => ((k >> i) & 1 ? box.max[i] : box.min[i])) as Vec3)
    );
    return {
        min: [0, 1, 2].map((i) => Math.min(...corners.map((p) => p[i]))) as Vec3,
        max: [0, 1, 2].map((i) => Math.max(...corners.map((p) => p[i]))) as Vec3
    };
}

/**
 * An object drawn in 3D: its solid and where its transforms put it, and
 * the node that fills it: itself, or the boolean it is an operand of, with
 * that one's material.
 */
export type Placed = {
    object: ObjectInfo;
    solid: Solid;
    world: Affine3;
    owner: number;
    material: number | null;
};

/** A boolean's operands placed, as its body combines them. */
export type SolidTree =
    | { kind: 'solid'; placed: Placed }
    | { kind: 'boolean'; operation: Operation; operands: SolidTree[]; grow?: number };

/** What the model fills in 3D: an object, or a boolean's tree. */
export type PlacedBody = {
    node: ObjectInfo | BooleanInfo | WrapInfo | LoftInfo;
    material: number | null;
    tree: SolidTree;
};

/**
 * The bodies the model fills, in its order, the tree's; those whose fields
 * have values. `solids` reads an object's shape: the 2D projects' as an
 * extrusion. With `ghosts`, those of the copies a mask leaves out.
 */
export function placedBodies(
    details: ProjectDetails,
    solids: (object: ObjectInfo) => Solid | null = (object) => solid(object.shape),
    ghosts = false
): PlacedBody[] {
    return drawnBodies(details, ghosts).flatMap(({ node, body }) => {
        const material = node.material ?? null;
        const tree = (inner: Body): SolidTree | null => {
            if (inner.kind === 'object') {
                const shape = solids(inner.object);
                const world = leafWorld3(details, inner);
                if (!shape || !world) return null;
                const placed = {
                    object: inner.object,
                    solid: shape,
                    world,
                    owner: node.id,
                    material
                };
                return { kind: 'solid', placed };
            }
            const operands = inner.operands.map(tree);
            if (operands.some((operand) => !operand)) return null;
            return {
                kind: 'boolean',
                operation: inner.operation,
                operands: operands as SolidTree[],
                grow: wrapReach(inner.node)
            };
        };
        const built = tree(body);
        return built ? [{ node, material, tree: built }] : [];
    });
}

/**
 * A tree's solids when it is one or a union of them, as copy nodes make:
 * drawn apart, they look as their union does. `null` when it subtracts or
 * intersects.
 */
export function unionSolids(tree: SolidTree): Placed[] | null {
    if (tree.kind === 'solid') return [tree.placed];
    if (tree.operation !== 'union') return null;
    const parts = tree.operands.map(unionSolids);
    return parts.some((part) => !part) ? null : (parts as Placed[][]).flat();
}

/** A tree's solids. */
export const treeSolids = (tree: SolidTree): Placed[] =>
    tree.kind === 'solid' ? [tree.placed] : tree.operands.flatMap(treeSolids);

/** A tree's bounds as the model takes them: a subtraction's its body's. */
function treeBounds(tree: SolidTree): Box3 | null {
    if (tree.kind === 'solid')
        return placedBounds(solidBounds(tree.placed.solid), tree.placed.world);
    const boxes = tree.operands.map(treeBounds);
    if (boxes.some((box) => !box)) return null;
    const all = boxes as Box3[];
    const by = tree.grow ?? 0;
    const grown = (box: Box3): Box3 => ({
        min: box.min.map((v) => v - by) as Vec3,
        max: box.max.map((v) => v + by) as Vec3
    });
    if (tree.operation === 'subtract') return grown(all[0]);
    const pick = tree.operation === 'union' ? [Math.min, Math.max] : [Math.max, Math.min];
    return grown({
        min: [0, 1, 2].map((i) => pick[0](...all.map((b) => b.min[i]))) as Vec3,
        max: [0, 1, 2].map((i) => pick[1](...all.map((b) => b.max[i]))) as Vec3
    });
}

/**
 * The 3D extent as the model computes it: the objects' bounding box and the
 * padding, in project units. `null` without objects or while one has no
 * values.
 */
export function extent3d(details: ProjectDetails): { box: Box3; outer: Box3 } | null {
    const bodies = drawnBodies(details);
    const placed = placedBodies(details);
    if (placed.length !== bodies.length) return null;
    const found = placed.map((body) => treeBounds(body.tree));
    if (found.some((box) => !box)) return null;
    const boxes = found as Box3[];
    // Sheets and wires bound the domain too.
    for (const points of [
        ...shownConductors(details).flatMap((entry) => entry.pieces),
        ...boardOutlines(details)
    ])
        boxes.push({
            min: [0, 1, 2].map((i) => Math.min(...points.map((p) => p[i]))) as Vec3,
            max: [0, 1, 2].map((i) => Math.max(...points.map((p) => p[i]))) as Vec3
        });
    boxes.push(...meshBoxes(details));
    if (!boxes.length) return null;
    const box: Box3 = {
        min: [0, 1, 2].map((i) => Math.min(...boxes.map((b) => b.min[i]))) as Vec3,
        max: [0, 1, 2].map((i) => Math.max(...boxes.map((b) => b.max[i]))) as Vec3
    };
    const pad = details.domain.padding;
    const p = (info: ExprInfo | undefined | null) => (info ? (constant(info.value) ?? 0) : 0);
    return {
        box,
        outer: {
            min: [box.min[0] - p(pad.x_min), box.min[1] - p(pad.y_min), box.min[2] - p(pad.z_min)],
            max: [box.max[0] + p(pad.x_max), box.max[1] + p(pad.y_max), box.max[2] + p(pad.z_max)]
        }
    };
}

/** A short summary of an object's solid and size where it is, for lists. */
export function solidSummary(details: ProjectDetails, object: ObjectInfo, unit: string): string {
    const shape = solid(object.shape);
    const world = objectWorld3(details, object);
    if (!shape || !world) return 'invalid bounds';
    const { min, max } = placedBounds(solidBounds(shape), world);
    const n = (v: number) => String(Number(v.toPrecision(4)));
    const size = [0, 1, 2].map((i) => n(max[i] - min[i])).join(' × ');
    const label =
        object.shape.type === 'box' ? 'box' : shapeLabels[object.shape.type].toLowerCase();
    return `${label} · ${size} ${unit}`;
}
