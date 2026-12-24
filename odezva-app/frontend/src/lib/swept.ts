import type {
    Axis,
    ExprInfo,
    ExpressionValue,
    NodeInfo,
    PointExprInfo,
    ProjectDetails,
    ShapeExprInfo,
    TransformExprInfo,
    VertexExprInfo
} from '$lib/generated/editor/models';
import type { ObjectInfo } from '$lib/nodes';

/** An extrude or a revolve: the solid its one sheet sweeps. */
export type SweepInfo = Extract<NodeInfo, { kind: 'extrude' | 'revolve' }>;
type SheetInfo = Extract<NodeInfo, { kind: 'sheet' }>;

export const isSweep = (node: NodeInfo): node is SweepInfo =>
    node.kind === 'extrude' || node.kind === 'revolve';

const AXES: Axis[] = ['x', 'y', 'z'];
const planeAxes: Record<Axis, [Axis, Axis]> = { x: ['y', 'z'], y: ['x', 'z'], z: ['x', 'y'] };
const third = (a: Axis, b: Axis) => AXES.find((axis) => axis !== a && axis !== b)!;

/** The sheet a sweep turns into a solid: its one child, else `null`. */
export function sweptSheet(details: ProjectDetails, node: SweepInfo): SheetInfo | null {
    const inside = details.geometry.filter((entry) => entry.parent === node.id);
    return inside.length === 1 && inside[0].kind === 'sheet' ? inside[0] : null;
}

/** A loft: the solid ruled between its sheets. */
export type LoftInfo = Extract<NodeInfo, { kind: 'loft' }>;

const copies = (node: NodeInfo) =>
    node.kind === 'array' ||
    node.kind === 'mirror' ||
    node.kind === 'polar' ||
    node.kind === 'symmetric';

/**
 * The sweep or loft a sheet is a profile of, so fills nothing itself: its
 * parent, or a loft around the copy node it is in.
 */
export function profileHolder(
    details: ProjectDetails,
    sheet: { parent?: number | null }
): SweepInfo | LoftInfo | null {
    const parent = details.geometry.find((entry) => entry.id === sheet.parent);
    if (!parent) return null;
    if (isSweep(parent) || parent.kind === 'loft') return parent;
    if (!copies(parent)) return null;
    const above = details.geometry.find((entry) => entry.id === parent.parent);
    return above?.kind === 'loft' ? above : null;
}

/** Whether a sheet is a sweep's or a loft's profile, so fills nothing itself. */
export const isProfile = (details: ProjectDetails, sheet: { parent?: number | null }) =>
    profileHolder(details, sheet) != null;

/**
 * A loft's stand-in until the server's surface comes: its first sheet
 * pushed from the lowest sheet to the highest, an array's copies counted
 * by its steps. `null` without a sheet in it.
 */
export function loftObject(details: ProjectDetails, node: LoftInfo): ObjectInfo | null {
    const inside = (parent: number) => details.geometry.filter((entry) => entry.parent === parent);
    const heights: number[] = [];
    let first: SheetInfo | null = null;
    for (const child of inside(node.id)) {
        const sheets = child.kind === 'sheet' ? [child] : copies(child) ? inside(child.id) : [];
        for (const sheet of sheets) {
            if (sheet.kind !== 'sheet' || sheet.at.value.kind !== 'value') continue;
            first ??= sheet;
            const at = sheet.at.value.value;
            heights.push(at);
            if (child.kind === 'array')
                for (const step of child.steps) {
                    const count = step.count.value;
                    const along = step.step[sheet.axis]?.value;
                    if (count.kind === 'value' && along?.kind === 'value')
                        heights.push(at + (count.value - 1) * along.value);
                }
        }
    }
    if (!first) return null;
    const low = Math.min(...heights);
    const high = Math.max(...heights);
    const shape = {
        type: 'extrusion',
        axis: first.axis,
        from: number(low),
        to: number(high > low ? high : low + 1e-9),
        profile: first.profile
    } as ShapeExprInfo;
    return {
        kind: 'object',
        id: node.id,
        name: node.name,
        path: node.path,
        parent: node.id,
        index: 0,
        enabled: node.enabled,
        tags: [],
        material: node.material ?? null,
        shape,
        transform: {}
    } as ObjectInfo;
}

const field = (expression: string, value: ExpressionValue): ExprInfo => ({ expression, value });
const number = (value: number): ExprInfo => field(String(value), { kind: 'value', value });

/** Two fields combined; a value still missing carries over. */
function combine(
    a: ExprInfo,
    b: ExprInfo,
    expression: string,
    f: (a: number, b: number) => number
) {
    const [x, y] = [a.value, b.value];
    if (x.kind === 'value' && y.kind === 'value')
        return field(expression, { kind: 'value', value: f(x.value, y.value) });
    if (x.kind === 'error') return field(expression, x);
    if (y.kind === 'error') return field(expression, y);
    return field(expression, { kind: 'unevaluated' });
}

/**
 * A sweep as the object the model makes of it, under the sweep so the
 * sweep's transform places it: an extrusion, or a revolve whose profile is
 * in its axis's half-plane, mirrored back when the sheet lies in another.
 * `null` without one sheet in it, as the model then fills nothing.
 */
export function sweptObject(details: ProjectDetails, node: SweepInfo): ObjectInfo | null {
    const sheet = sweptSheet(details, node);
    if (!sheet) return null;
    const base = {
        kind: 'object' as const,
        id: node.id,
        name: node.name,
        path: node.path,
        parent: node.id,
        index: 0,
        enabled: node.enabled,
        tags: [],
        material: node.material ?? null
    };
    if (node.kind === 'extrude') {
        const to = combine(
            sheet.at,
            node.height,
            `${sheet.at.expression} + ${node.height.expression}`,
            (a, b) => a + b
        );
        const shape: ShapeExprInfo = {
            type: 'extrusion',
            axis: sheet.axis,
            from: sheet.at,
            to,
            profile: sheet.profile,
            taper: node.taper
        } as ShapeExprInfo;
        return { ...base, shape, transform: {} } as ObjectInfo;
    }
    const axis = node.axis;
    const normal = sheet.axis;
    if (axis === normal) return null;
    const radial = planeAxes[axis][0];
    const across = third(axis, radial);
    const own = third(axis, normal);
    const mirrored = own !== radial;
    let profile = sheet.profile;
    if (mirrored) profile = renamed(profile, own, radial);
    const first = planeAxes[normal][0] === own ? radial : planeAxes[normal][0];
    if (first !== radial) profile = transposed(profile);
    const given = (a: Axis) => node.origin?.[a] ?? number(0);
    const origin: PointExprInfo = {
        [axis]: given(axis),
        [radial]: given(mirrored ? across : radial),
        [across]: sheet.at
    };
    const shape = {
        type: 'revolve',
        axis,
        origin,
        profile,
        start_angle: node.start_angle,
        end_angle: node.end_angle
    } as ShapeExprInfo;
    return { ...base, shape, transform: mirrored ? swap(axis, radial, across) : {} } as ObjectInfo;
}

/**
 * The mirror swapping axes `a` and `b`, as a stored transform: a quarter
 * turn about `axis` after flipping one of them. Rotations turn +x towards
 * +z about y, +x towards +y about z, +y towards +z about x.
 */
function swap(axis: Axis, a: Axis, b: Axis): TransformExprInfo {
    // The quarter turn takes the first of the other two to the second,
    // and the second to minus the first.
    const [p] = planeAxes[axis];
    const scale =
        p === a ? { [a]: number(1), [b]: number(-1) } : { [a]: number(-1), [b]: number(1) };
    return { axis, rotate: number(90), scale };
}

/** A plane shape's `from` coordinates given as `to`'s. */
function renamed(shape: ShapeExprInfo, from: Axis, to: Axis): ShapeExprInfo {
    const point = <P extends PointExprInfo>(p: P): P => {
        const { [from]: moved, ...rest } = p;
        return { ...rest, [to]: moved } as unknown as P;
    };
    const vertex = (v: VertexExprInfo): VertexExprInfo => {
        const moved = point(v as PointExprInfo) as VertexExprInfo;
        return v.through ? { ...moved, through: point(v.through) } : moved;
    };
    const edge = (name: string) =>
        name
            .split('·')
            .map((side) => (side.startsWith(`${from}_`) ? `${to}${side.slice(from.length)}` : side))
            .join('·');
    switch (shape.type) {
        case 'box':
            return {
                ...shape,
                min: point(shape.min),
                max: point(shape.max),
                bevels: shape.bevels?.map((bevel) => ({ ...bevel, edges: bevel.edges.map(edge) }))
            };
        case 'polygon':
            return {
                ...shape,
                points: shape.points.map(vertex),
                holes: shape.holes?.map((hole) => hole.map(vertex))
            };
        case 'path':
            return { ...shape, points: shape.points.map(vertex) };
        case 'circle':
        case 'ellipse':
        case 'ring':
            return { ...shape, center: point(shape.center) };
        default:
            return shape;
    }
}

/** A plane shape read in its plane's other order: radii swap, angles mirror. */
function transposed(shape: ShapeExprInfo): ShapeExprInfo {
    const mirror = (angle: ExprInfo | null | undefined) =>
        angle && combine(angle, angle, `90 - (${angle.expression})`, (a) => 90 - a);
    switch (shape.type) {
        case 'ellipse':
            return { ...shape, radii: { x: shape.radii.z, z: shape.radii.x } };
        case 'ring':
            return {
                ...shape,
                start_angle: mirror(shape.end_angle) ?? undefined,
                end_angle: mirror(shape.start_angle) ?? undefined
            };
        default:
            return shape;
    }
}
