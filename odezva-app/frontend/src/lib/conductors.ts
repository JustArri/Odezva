import type {
    Axis,
    ExprInfo,
    NodeInfo,
    NodeInput,
    PointExprInfo,
    ProjectDetails,
    ShapeExprInfo
} from '$lib/generated/editor/models';
import { constant } from '$lib/geometry';
import { copyMaps, isCopying } from '$lib/copies';
import { compose3, apply3, transform3, profileAxes, type Affine3, type Vec3 } from '$lib/solids';
import { ancestors, groupEnabled } from '$lib/transform';
import { isProfile } from '$lib/swept';
import { formatNumber } from '$lib/units';
import { outline, outlineLoops, type Outline } from '$lib/shapes';
import { oriented, signedArea } from '$lib/contours';
import type { XZ } from '$lib/transform';
import {
    boardCopper,
    boardCopperMaterial,
    boardSummary,
    isBoard,
    type BoardInfo
} from '$lib/boards';
import type { BoardView } from '$lib/generated/editor/models';

type BoardViews = (details: ProjectDetails, node: BoardInfo) => BoardView | null;
let boardView: BoardViews = () => null;

/** Where boards' views come from: the GUI's fetched ones. */
export function useBoardViews(views: BoardViews) {
    boardView = views;
}

/** A conducting surface of no thickness, in the plane across its axis. */
export type SheetInfo = Extract<NodeInfo, { kind: 'sheet' }>;
/** A conductor thinner than the cells, along a path of points. */
export type WireInfo = Extract<NodeInfo, { kind: 'wire' }>;
/** Sheets, wires and boards: leaves of conductors, a board's of its copper. */
export type ConductorInfo = SheetInfo | WireInfo | BoardInfo;

export const isConductor = (node: NodeInfo): node is ConductorInfo =>
    node.kind === 'sheet' || node.kind === 'wire' || node.kind === 'board';

/** A conductor's material: a board's copper, its first copper layer's. */
export const conductorMaterial = (details: ProjectDetails, node: ConductorInfo) =>
    node.kind === 'board'
        ? boardCopperMaterial(details, node, boardView(details, node))
        : node.material;

const value = (info: ExprInfo | undefined | null) => (info ? constant(info.value) : null);

/**
 * Where a node's copies are: its transform, then each holder's, with the
 * copies of every copy node around it; empty while one has no place.
 */
export function nodeMaps(details: ProjectDetails, node: NodeInfo): Affine3[] {
    const own = transform3(node.transform);
    if (!own) return [];
    let maps = [own];
    for (const holder of ancestors(details, node.parent)) {
        if (isCopying(holder)) {
            const copies = copyMaps(holder);
            if (!copies) return [];
            maps = copies.flatMap(({ map }) => maps.map((inner) => compose3(map, inner)));
        }
        const outer = transform3(holder.transform);
        if (!outer) return [];
        maps = maps.map((inner) => compose3(outer, inner));
    }
    return maps;
}

/** A point's (x, y, z), with 0 for an axis it does not give. */
function vec(point: PointExprInfo): Vec3 | null {
    const [x, y, z] = [point.x, point.y, point.z].map((field) => (field ? value(field) : 0));
    return x == null || y == null || z == null ? null : [x, y, z];
}

/** A filled face of a sheet: its outline and the holes it leaves out. */
export type SheetFace = { outer: Vec3[]; holes: Vec3[][] };

/**
 * A sheet's faces in its own frame, at `at`: its profile as the solver
 * takes it, bevels cut, arcs and fillets in short chords, holes kept. A 2D
 * sheet is a segment along the plane's other axis, one face of two points.
 */
export function sheetFaces(sheet: SheetInfo, space: boolean): SheetFace[] | null {
    const at = value(sheet.at);
    if (at == null) return null;
    const shape = sheet.profile;
    if (!space) {
        if (shape.type !== 'box') return null;
        const along: Axis = sheet.axis === 'x' ? 'z' : 'x';
        const [start, end] = [value(shape.min[along]), value(shape.max[along])];
        if (start == null || end == null) return null;
        const p = (t: number): Vec3 => {
            const q: Vec3 = [0, 0, 0];
            q[index[sheet.axis]] = at;
            q[index[along]] = t;
            return q;
        };
        return [{ outer: [p(start), p(end)], holes: [] }];
    }
    const [u, v] = profileAxes[sheet.axis];
    const drawn = outline(inPlane(shape, u, v));
    if (!drawn) return null;
    const place = ([a, b]: XZ): Vec3 => {
        const p: Vec3 = [0, 0, 0];
        p[index[sheet.axis]] = at;
        p[index[u]] = a;
        p[index[v]] = b;
        return p;
    };
    return planeFaces(drawn).map((face) => ({
        outer: face.outer.map(place),
        holes: face.holes.map((hole) => hole.map(place))
    }));
}

/**
 * A profile in its plane's axes as a shape in x and z, as the solver reads
 * it: `u` becomes x, `v` z, and bevels' edges are named so. Radii and
 * angles already lie in the plane.
 */
function inPlane(shape: ShapeExprInfo, u: Axis, v: Axis): ShapeExprInfo {
    const coordinates = new Set(['x', 'y', 'z']);
    const isPoint = (node: Record<string, unknown>) =>
        !('expression' in node) && Object.keys(node).some((key) => coordinates.has(key));
    const edge = (name: string) =>
        name
            .split('·')
            .map((part) => {
                const [axis, side] = part.trim().split('_');
                return axis === u ? `x_${side}` : axis === v ? `z_${side}` : part;
            })
            .join('·');
    const map = (node: unknown, key = ''): unknown => {
        if (Array.isArray(node)) {
            return key === 'edges'
                ? node.map((name) => edge(String(name)))
                : node.map((n) => map(n));
        }
        if (!node || typeof node !== 'object' || key === 'radii') return node;
        const record = node as Record<string, unknown>;
        const out: Record<string, unknown> = {};
        for (const [field, inner] of Object.entries(record)) {
            if (isPoint(record) && coordinates.has(field)) continue;
            out[field] = map(inner, field);
        }
        if (isPoint(record)) {
            if (record[u] !== undefined) out.x = record[u];
            if (record[v] !== undefined) out.z = record[v];
        }
        return out;
    };
    return map(shape) as ShapeExprInfo;
}

/**
 * An outline's faces: each loop that turns counterclockwise with the holes
 * inside it that turn the other way. A trace's overlapping parts are faces
 * of their own.
 */
function planeFaces(drawn: Outline): { outer: XZ[]; holes: XZ[][] }[] {
    const loops = outlineLoops(drawn);
    // Holes turn against their outline, so the nonzero rule leaves them out.
    if (drawn.kind === 'ring') {
        // Both of a ring's circles turn the same way: the inner one is its hole.
        return [{ outer: oriented(loops[0]), holes: loops.slice(1).map((l) => oriented(l, true)) }];
    }
    if (drawn.kind !== 'loops')
        return loops.map((outer) => ({ outer: oriented(outer), holes: [] }));
    const faces = loops
        .filter((loop) => signedArea(loop) >= 0)
        .map((outer) => ({ outer, holes: [] as XZ[][] }));
    for (const hole of loops.filter((loop) => signedArea(loop) < 0)) {
        const face = faces.find((each) => inside(hole[0], each.outer));
        face?.holes.push(hole);
    }
    return faces;
}

/** Whether `point` lies inside the loop `points`. */
function inside([x, z]: XZ, points: XZ[]): boolean {
    let within = false;
    for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
        const [a, b] = [points[i], points[j]];
        if (a[1] > z !== b[1] > z && x < ((b[0] - a[0]) * (z - a[1])) / (b[1] - a[1]) + a[0]) {
            within = !within;
        }
    }
    return within;
}

const index: Record<Axis, number> = { x: 0, y: 1, z: 2 };

/**
 * A wire's polyline as the solver meshes it: along x, then y, then z between
 * points, or straight from each to the next.
 */
export function wirePath(wire: WireInfo): Vec3[] | null {
    const points = wire.path.map(vec);
    if (points.some((point) => !point) || points.length < 2) return null;
    if (wire.straight) return points as Vec3[];
    const path: Vec3[] = [points[0]!];
    for (const next of points.slice(1) as Vec3[]) {
        let at = path[path.length - 1];
        for (const axis of [0, 1, 2]) {
            if (at[axis] === next[axis]) continue;
            at = [...at] as Vec3;
            at[axis] = next[axis];
            path.push(at);
        }
    }
    return path;
}

/** Each copy's loops where they are: a sheet's outline and holes, a wire's path, or a board's copper. */
export function conductorPieces(details: ProjectDetails, node: ConductorInfo): Vec3[][] {
    return conductorFaces(details, node).flatMap((face) => [face.outer, ...face.holes]);
}

/**
 * Each copy's faces where they are: a sheet's, holes and all, or a wire's
 * path and each piece of a board's copper as a face without holes.
 */
export function conductorFaces(
    details: ProjectDetails,
    node: ConductorInfo,
    skip?: (id: number) => boolean
): SheetFace[] {
    const space = details.domain.dimension === 'three';
    if (node.kind === 'board') {
        const view = boardView(details, node);
        if (!view) return [];
        const pieces = boardCopper(view, details, node, skip);
        return nodeMaps(details, node).flatMap((map) =>
            pieces.map((piece) => ({ outer: piece.map((p) => apply3(map, p)), holes: [] }))
        );
    }
    const path = node.kind === 'wire' ? wirePath(node) : null;
    const local: SheetFace[] | null =
        node.kind === 'sheet' ? sheetFaces(node, space) : path && [{ outer: path, holes: [] }];
    if (!local) return [];
    const placed = (map: Affine3) => (points: Vec3[]) => points.map((p) => apply3(map, p));
    return nodeMaps(details, node).flatMap((map) =>
        local.map((face) => ({
            outer: placed(map)(face.outer),
            holes: face.holes.map(placed(map))
        }))
    );
}

/**
 * The enabled boards' outlines at their bottom and top, where their copies
 * are: what a board takes up even without copper.
 */
export function boardOutlines(details: ProjectDetails): Vec3[][] {
    return details.geometry
        .filter(isBoard)
        .filter((node) => node.enabled && groupEnabled(details, node.parent))
        .flatMap((node) => {
            const view = boardView(details, node);
            if (!view?.layers.length) return [];
            const bottom = Math.min(...view.layers.map((layer) => layer.bottom));
            const top = Math.max(...view.layers.map((layer) => layer.top));
            const loops = view.outline.flatMap((loop) =>
                [bottom, top].map((z) => loop.map(([x, y]) => [x, y, z] as Vec3))
            );
            return nodeMaps(details, node).flatMap((map) =>
                loops.map((loop) => loop.map((p) => apply3(map, p)))
            );
        });
}

/**
 * The enabled sheets and wires, each with its copies' faces where they are,
 * and every loop of them, holes too, as pieces; a board's copper less what
 * `skip` names.
 */
export function shownConductors(
    details: ProjectDetails,
    skip?: (id: number) => boolean
): { node: ConductorInfo; pieces: Vec3[][]; faces: SheetFace[] }[] {
    return details.geometry
        .filter(isConductor)
        .filter((node) => node.enabled && groupEnabled(details, node.parent))
        .filter((node) => !isProfile(details, node))
        .map((node) => {
            const faces = conductorFaces(details, node, skip);
            return { node, faces, pieces: faces.flatMap((face) => [face.outer, ...face.holes]) };
        })
        .filter((entry) => entry.pieces.length);
}

/** One line on a conductor: where it is and how big. */
export function conductorSummary(
    details: ProjectDetails,
    node: ConductorInfo,
    unit: string
): string {
    if (node.kind === 'board') return boardSummary(boardView(details, node), unit);
    if (node.kind === 'wire') {
        const radius = value(node.radius);
        const points = node.path.length;
        return `${points} points · r ${radius == null ? '?' : formatNumber(radius)} ${unit}`;
    }
    const at = value(node.at);
    return `${node.axis} = ${at == null ? '?' : formatNumber(at)} ${unit}`;
}

/**
 * A new sheet over the top of `box` (in 2D along x at its top), or a wire
 * up its side along z; a 10 unit one at the origin without a box.
 */
export function newConductor(
    kind: 'sheet' | 'polygon' | 'wire',
    material: number,
    parent: number | null,
    space: boolean,
    name: string,
    box: { x: [number, number]; y?: [number, number]; z: [number, number] } | null
): NodeInput {
    const at = formatNumber;
    const [x, y, z] = [box?.x ?? [0, 10], box?.y ?? [0, 10], box?.z ?? [0, 10]];
    const common = { name, parent };
    if (kind === 'wire')
        return {
            ...common,
            kind: 'wire',
            material,
            path: [
                { x: at(x[1]), y: at(y[0]), z: at(z[0]) },
                { x: at(x[1]), y: at(y[0]), z: at(z[1]) }
            ],
            radius: at(Math.max(z[1] - z[0], 1) / 100)
        };
    return {
        ...common,
        kind: 'sheet',
        axis: 'z',
        at: at(z[1]),
        material,
        profile:
            kind === 'polygon' && space
                ? {
                      type: 'polygon',
                      points: [
                          { x: at(x[0]), y: at(y[0]) },
                          { x: at(x[1]), y: at(y[0]) },
                          { x: at(x[1]), y: at((y[0] + y[1]) / 2) },
                          { x: at((x[0] + x[1]) / 2), y: at(y[1]) },
                          { x: at(x[0]), y: at((y[0] + y[1]) / 2) }
                      ]
                  }
                : space
                  ? {
                        type: 'box',
                        min: { x: at(x[0]), y: at(y[0]) },
                        max: { x: at(x[1]), y: at(y[1]) }
                    }
                  : { type: 'box', min: { x: at(x[0]) }, max: { x: at(x[1]) } }
    };
}
