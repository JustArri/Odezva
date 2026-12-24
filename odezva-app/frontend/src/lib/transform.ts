import type {
    Affine as PlacedMap,
    ExprInfo,
    NodeInfo,
    ProjectDetails,
    TransformExprInfo,
    TransformString
} from '$lib/generated/editor/models';
import { holdersOf, type HolderInfo, type ObjectInfo } from '$lib/nodes';
import { constant } from '$lib/geometry';

export type XZ = [number, number];

/**
 * An affine map of the x–z plane in project units: `p ↦ m·p + o`, `m` as
 * rows. 1D uses its z part.
 */
export type Affine = { m: [[number, number], [number, number]]; o: XZ };

export const IDENTITY: Affine = {
    m: [
        [1, 0],
        [0, 1]
    ],
    o: [0, 0]
};

const radians = (degrees: number) => (degrees * Math.PI) / 180;

export function apply(map: Affine, [x, z]: XZ): XZ {
    const { m, o } = map;
    return [m[0][0] * x + m[0][1] * z + o[0], m[1][0] * x + m[1][1] * z + o[1]];
}

/** Applies the linear part only, to a direction or a difference. */
export function applyLinear(map: Affine, [x, z]: XZ): XZ {
    const { m } = map;
    return [m[0][0] * x + m[0][1] * z, m[1][0] * x + m[1][1] * z];
}

/** `outer` after `inner`. */
export function compose(outer: Affine, inner: Affine): Affine {
    const a = outer.m;
    const b = inner.m;
    return {
        m: [
            [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
            [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]]
        ],
        o: apply(outer, inner.o)
    };
}

export const determinant = (map: Affine) => map.m[0][0] * map.m[1][1] - map.m[0][1] * map.m[1][0];

export function inverse(map: Affine): Affine | null {
    const det = determinant(map);
    if (!det) return null;
    const [[a, b], [c, d]] = map.m;
    const m: Affine['m'] = [
        [d / det, -b / det],
        [-c / det, a / det]
    ];
    const o = applyLinear({ m, o: [0, 0] }, map.o);
    return { m, o: [-o[0], -o[1]] };
}

export const isIdentity = (map: Affine) =>
    map.m[0][0] === 1 &&
    map.m[0][1] === 0 &&
    map.m[1][0] === 0 &&
    map.m[1][1] === 1 &&
    map.o[0] === 0 &&
    map.o[1] === 0;

/** The parts of a transform as numbers, rotate in degrees. */
export type TransformValues = {
    translate: XZ;
    rotate: number;
    scale: XZ;
    origin: XZ;
};

/** A transform's values, or `null` while one has none. */
export function transformValues(transform: TransformExprInfo | undefined): TransformValues | null {
    let missing = false;
    const v = (info: ExprInfo | undefined | null, fallback: number) => {
        if (!info) return fallback;
        const value = constant(info.value);
        if (value == null) missing = true;
        return value ?? fallback;
    };
    const t = transform ?? {};
    const values: TransformValues = {
        translate: [v(t.translate?.x, 0), v(t.translate?.z, 0)],
        rotate: v(t.rotate, 0),
        scale: [v(t.scale?.x, 1), v(t.scale?.z, 1)],
        origin: [v(t.origin?.x, 0), v(t.origin?.z, 0)]
    };
    return missing ? null : values;
}

/** Scales and rotates about the origin, then translates, as the model does. */
export function affineOf(values: TransformValues): Affine {
    const [s, c] = [Math.sin(radians(values.rotate)), Math.cos(radians(values.rotate))];
    const [sx, sz] = values.scale;
    const m: Affine['m'] = [
        [c * sx, -s * sz],
        [s * sx, c * sz]
    ];
    const turned = applyLinear({ m, o: [0, 0] }, values.origin);
    return {
        m,
        o: [
            values.translate[0] + values.origin[0] - turned[0],
            values.translate[1] + values.origin[1] - turned[1]
        ]
    };
}

/** The map of a stored transform, or `null` while a field has no value. */
export function transformMap(transform: TransformExprInfo | undefined): Affine | null {
    const values = transformValues(transform);
    return values && affineOf(values);
}

/** `group` and the groups and booleans it is in, innermost first. */
export function ancestors(details: ProjectDetails, group: number | null | undefined): HolderInfo[] {
    const chain: HolderInfo[] = [];
    const holders = holdersOf(details);
    let next = group;
    while (next != null) {
        const found = holders.find((entry) => entry.id === next);
        if (!found || chain.includes(found)) break;
        chain.push(found);
        next = found.parent;
    }
    return chain;
}

type Mapped = Pick<NodeInfo, 'transform' | 'place' | 'top_level' | 'placed_map'>;

/** Whether a node's map is its placement, which the server works out, not its transform. */
export const isPlaced = (node: Pick<NodeInfo, 'place' | 'top_level'>) =>
    !!node.place || !!node.top_level;

/**
 * The holders whose maps move what is in `group`, innermost first: up to
 * the first top-level one, which has left the rest.
 */
export function mapHolders(details: ProjectDetails, group: number | null | undefined) {
    const chain: HolderInfo[] = [];
    for (const holder of ancestors(details, group)) {
        chain.push(holder);
        if (holder.top_level) break;
    }
    return chain;
}

/** The holders whose maps move `node`: none for a top-level node. */
export const nodeHolders = (
    details: ProjectDetails,
    node: Pick<NodeInfo, 'parent' | 'top_level'>
) => (node.top_level ? [] : mapHolders(details, node.parent));

/** A placed map's x–z part. */
export function planeMap(map: PlacedMap): Affine {
    const { matrix: m, offset: o } = map;
    return {
        m: [
            [m[0][0], m[0][2]],
            [m[2][0], m[2][2]]
        ],
        o: [o[0], o[2]]
    };
}

/** A node's map to its holder's frame: its placement, or its transform. */
export function ownMap(node: Mapped): Affine | null {
    if (isPlaced(node)) return node.placed_map ? planeMap(node.placed_map) : null;
    return transformMap(node.transform);
}

/** The map of what is in `group` to where it is: its groups' maps. */
export function groupWorld(
    details: ProjectDetails,
    group: number | null | undefined
): Affine | null {
    let world: Affine = IDENTITY;
    for (const entry of mapHolders(details, group)) {
        const map = ownMap(entry);
        if (!map) return null;
        world = compose(map, world);
    }
    return world;
}

/** Where an object's shape is: its own map, then its groups'. */
export function objectWorld(details: ProjectDetails, object: ObjectInfo): Affine | null {
    const outer = object.top_level ? IDENTITY : groupWorld(details, object.parent);
    const own = ownMap(object);
    return outer && own && compose(outer, own);
}

/** Whether `group` and the groups it is in are enabled. */
export function groupEnabled(details: ProjectDetails, group: number | null | undefined): boolean {
    return ancestors(details, group).every((entry) => entry.enabled);
}

/**
 * The SVG `matrix()` that draws a path given with z negated (as
 * `outlinePath` gives it) where the map puts it, still with z negated.
 */
export function svgMatrix(map: Affine): string {
    const { m, o } = map;
    return `matrix(${m[0][0]} ${-m[1][0]} ${-m[0][1]} ${m[1][1]} ${o[0]} ${-o[1]})`;
}

const fmt = (value: number) => String(Number(value.toPrecision(9)));

/**
 * A transform request from values: parts at their neutral value are left
 * out, so an identity is `{}`. 1D projects give z only.
 */
export function transformSource(values: TransformValues, flat: boolean): TransformString {
    const point = ([x, z]: XZ) => (flat ? { x: fmt(x), z: fmt(z) } : { z: fmt(z) });
    const source: TransformString = {};
    if (values.translate[0] || values.translate[1]) source.translate = point(values.translate);
    if (flat && values.rotate) source.rotate = fmt(values.rotate);
    if (values.scale[0] !== 1 || values.scale[1] !== 1)
        source.scale = flat
            ? { x: fmt(values.scale[0]), z: fmt(values.scale[1]) }
            : { z: fmt(values.scale[1]) };
    if (values.origin[0] || values.origin[1]) source.origin = point(values.origin);
    return source;
}

/** Whether every field of a transform is a plain number, so a drag may set it. */
export function plainTransform(transform: TransformExprInfo | undefined): boolean {
    const fields: (ExprInfo | null | undefined)[] = [
        transform?.translate?.x,
        transform?.translate?.z,
        transform?.rotate,
        transform?.scale?.x,
        transform?.scale?.z,
        transform?.origin?.x,
        transform?.origin?.z
    ];
    return fields.every((field) => !field || /^\s*-?[\d.]+(e-?\d+)?\s*$/i.test(field.expression));
}
