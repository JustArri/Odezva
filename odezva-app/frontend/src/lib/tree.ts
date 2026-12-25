import type { NodeInfo, Operation, ProjectDetails } from '$lib/generated/editor/models';
import {
    type BooleanInfo,
    type CopyInfo,
    type HolderInfo,
    type ObjectInfo,
    type WrapInfo,
    holdersOf,
    isObject,
    isWrap,
    wrapReach
} from '$lib/nodes';
import { ancestors, compose, groupWorld, inverse, objectWorld, type Affine } from '$lib/transform';
import { compose3, objectWorld3, type Affine3 } from '$lib/solids';
import { holderWorld3, isCopying, planeMap, worldCopies } from '$lib/copies';
import { outline, outlineBounds, placed, type Bounds } from '$lib/shapes';
import { isConductor, type ConductorInfo } from '$lib/conductors';
import { isMesh, type MeshInfo } from '$lib/meshes';
import { isSweep, loftObject, sweptObject, type LoftInfo } from '$lib/swept';

export type Row =
    | { kind: HolderInfo['kind']; item: HolderInfo; depth: number; size: number }
    | { kind: 'object'; item: ObjectInfo; depth: number }
    | { kind: 'leaf'; item: ConductorInfo | MeshInfo; depth: number };

/** Whether `node` is `within` or inside it. */
export function isInside(details: ProjectDetails, node: number | null | undefined, within: number) {
    return ancestors(details, node).some((entry) => entry.id === within);
}

/** Whether node `id`, a leaf or a holder, is `within` or inside it. */
export function isWithin(details: ProjectDetails, id: number, within: number) {
    if (id === within) return true;
    const node = details.geometry.find((entry) => entry.id === id);
    return node?.parent != null && isInside(details, node.parent, within);
}

/** What is inside a group or boolean, at any depth. */
export function descendants(details: ProjectDetails, holder: number) {
    return {
        holders: holdersOf(details).filter(
            (entry) => entry.id !== holder && isInside(details, entry.id, holder)
        ),
        objects: details.geometry.filter(
            (node): node is ObjectInfo => isObject(node) && isInside(details, node.parent, holder)
        )
    };
}

/** What is directly in `parent` (null: the top), in the list's order: the last in front. */
export function children(details: ProjectDetails, parent: number | null): NodeInfo[] {
    return details.geometry
        .filter((entry) => (entry.parent ?? null) === parent)
        .sort((a, b) => a.index - b.index);
}

/** The tree as rows, in the list's order; collapsed nodes hide theirs. */
/**
 * Whether a row is closed: `collapsed` toggles it from how it starts, a
 * board's layers, vias and parts closed, as they hold many nets and parts.
 */
export const isCollapsed = (collapsed: Set<number>, node: NodeInfo) =>
    collapsed.has(node.id) !==
    (node.kind === 'board_layer' || node.kind === 'board_vias' || node.kind === 'board_parts');

/**
 * `collapsed` with node `holder` and every node holding it open, so what is
 * in it shows: what a view picked, the tree unfolds to.
 */
export function unfoldedTo(
    details: ProjectDetails,
    collapsed: Set<number>,
    holder: number
): Set<number> {
    const next = new Set(collapsed);
    const first = details.geometry.find((node) => node.id === holder);
    for (const node of first ? [first, ...ancestors(details, first.parent)] : [])
        if (isCollapsed(next, node) && !next.delete(node.id)) next.add(node.id);
    return next;
}

export function treeRows(details: ProjectDetails, collapsed: Set<number>): Row[] {
    const rows: Row[] = [];
    const visit = (parent: number | null, depth: number) => {
        if (depth > details.geometry.length) return;
        for (const child of children(details, parent)) {
            if (isObject(child)) {
                rows.push({ kind: 'object', item: child, depth });
                continue;
            }
            if (isConductor(child) || isMesh(child)) {
                rows.push({ kind: 'leaf', item: child, depth });
                // A board holds its layers, vias and parts.
                if (child.kind === 'board' && !isCollapsed(collapsed, child))
                    visit(child.id, depth + 1);
                continue;
            }
            const inside = descendants(details, child.id);
            rows.push({
                kind: child.kind,
                item: child,
                depth,
                size:
                    isSweep(child) || child.kind === 'loft'
                        ? children(details, child.id).length
                        : inside.objects.length + inside.holders.length
            });
            if (!isCollapsed(collapsed, child)) visit(child.id, depth + 1);
        }
    };
    visit(null, 0);
    return rows;
}

/** Every object in the tree's order, depth first, operands too. */
export function treeOrder(details: ProjectDetails): ObjectInfo[] {
    const result: ObjectInfo[] = [];
    const visit = (parent: number | null, depth: number) => {
        if (depth > details.geometry.length) return;
        for (const child of children(details, parent)) {
            if (isObject(child)) result.push(child);
            else if (!isConductor(child)) visit(child.id, depth + 1);
        }
    };
    visit(null, 0);
    return result;
}

/**
 * What a boolean combines: objects, and booleans of them; a group inside
 * one counts as the union of what it holds.
 */
export type Body =
    /**
     * `copy`, when it is a copy, maps where the object is to where the copy
     * is; `details`, when copies differ by their indices, are the project as
     * this copy sees it, its graded nodes' fields its own.
     */
    | { kind: 'object'; object: ObjectInfo; copy?: Affine3; details?: ProjectDetails }
    | { kind: 'boolean'; node: HolderInfo; operation: Operation; operands: Body[] };

/** A body the model fills, under the object or boolean that fills it. */
export type Drawn = { node: ObjectInfo | BooleanInfo | WrapInfo | LoftInfo; body: Body };

/** The copies masked arrays leave out, by array id: their indices as JSON. */
function absentCopies(details: ProjectDetails): Map<number, Set<string>> {
    const absent = new Map<number, Set<string>>();
    for (const array of details.cell_states ?? []) {
        if (!array.absent) continue;
        const left = array.copies.filter((copy) => copy.state === 0);
        absent.set(array.id, new Set(left.map((copy) => JSON.stringify(copy.index))));
    }
    return absent;
}

/**
 * What the model fills, in its order, the later in front: each enabled
 * object or boolean not inside a boolean, as the editor's model flattens
 * the tree. A boolean with nothing to combine is left out. With `ghosts`,
 * instead what the copies a mask leaves out would fill, each copy's
 * bodies apart; not those inside a boolean.
 */
export function drawnBodies(details: ProjectDetails, ghosts = false): Drawn[] {
    const limit = details.geometry.length;
    const absent = absentCopies(details);
    const swaps = copySwaps(details);
    /** The details as copy `path` sees them: its graded nodes' fields for it. */
    const forCopy = (d: ProjectDetails, path: number[][]): ProjectDetails => {
        const swap = swaps.get(JSON.stringify(path));
        if (!swap) return d;
        return {
            ...d,
            geometry: d.geometry.map((node) => {
                const fields = swap.get(node.id);
                return fields ? ({ ...node, ...fields } as NodeInfo) : node;
            })
        };
    };
    /** A copy node's copies where it is; just the one while they have no place. */
    const copiesOf = (d: ProjectDetails, node: CopyInfo, path: number[][]) =>
        worldCopies(node, holderWorld3(d, node.id))?.map(({ index, map }) => ({
            map,
            path: [...path, index],
            d: forCopy(d, [...path, index]),
            absent: absent.get(node.id)?.has(JSON.stringify(index)) ?? false
        })) ?? [{ map: null, path, d, absent: false }];
    const present = (d: ProjectDetails, node: CopyInfo, path: number[][]) =>
        copiesOf(d, node, path).filter((copy) => !copy.absent);
    const leaf = (d: ProjectDetails, object: ObjectInfo): Body =>
        d === details ? { kind: 'object', object } : { kind: 'object', object, details: d };
    const operands = (
        d: ProjectDetails,
        parent: number,
        depth: number,
        path: number[][]
    ): Body[] =>
        depth > limit
            ? []
            : children(d, parent).flatMap((child): Body[] => {
                  // Meshes draw on their own, as their triangles.
                  if (!child.enabled || isConductor(child) || isMesh(child)) return [];
                  if (isObject(child)) return [leaf(d, child)];
                  if (isSweep(child)) {
                      const object = sweptObject(d, child);
                      return object ? [leaf(d, object)] : [];
                  }
                  if (child.kind === 'loft') {
                      const object = loftObject(d, child);
                      return object ? [leaf(d, object)] : [];
                  }
                  const inner = isCopying(child)
                      ? present(d, child, path).flatMap((copy) =>
                            operands(copy.d, child.id, depth + 1, copy.path).map((body) =>
                                copied(body, copy.map)
                            )
                        )
                      : operands(d, child.id, depth + 1, path);
                  if (!inner.length) return [];
                  const operation = child.kind === 'boolean' ? child.operation : 'union';
                  return [{ kind: 'boolean', node: child, operation, operands: inner }];
              });
    const visit = (
        d: ProjectDetails,
        parent: number | null,
        depth: number,
        path: number[][],
        ghost = false
    ): Drawn[] => {
        const result: Drawn[] = [];
        if (depth > limit) return result;
        for (const child of children(d, parent)) {
            if (!child.enabled || isConductor(child) || isMesh(child)) continue;
            if (isObject(child)) {
                if (!ghost) result.push({ node: child, body: leaf(d, child) });
            } else if (isSweep(child)) {
                const object = sweptObject(d, child);
                if (object && !ghost) result.push({ node: object, body: leaf(d, object) });
            } else if (child.kind === 'loft') {
                // Drawn as the server makes it; a stand-in until then.
                const object = loftObject(d, child);
                if (object && !ghost)
                    result.push({
                        node: child,
                        body: {
                            kind: 'boolean',
                            node: child,
                            operation: 'union',
                            operands: [leaf(d, object)]
                        }
                    });
            } else if (child.kind === 'group')
                result.push(...visit(d, child.id, depth + 1, path, ghost));
            else if (isCopying(child) && ghost) {
                // Left-out copies' bodies, and those left out deeper in the others.
                for (const copy of copiesOf(d, child, path))
                    result.push(
                        ...visit(copy.d, child.id, depth + 1, copy.path, !copy.absent).map(
                            (drawn) => ({ ...drawn, body: copied(drawn.body, copy.map) })
                        )
                    );
            } else if (isCopying(child)) {
                // Each body inside as one union of its copies, as the model has it.
                const copies = present(d, child, path).map((copy) =>
                    visit(copy.d, child.id, depth + 1, copy.path).map((drawn) => ({
                        ...drawn,
                        body: copied(drawn.body, copy.map)
                    }))
                );
                if (!copies.length) continue;
                if (copies.length === 1) {
                    result.push(...copies[0]);
                    continue;
                }
                for (const [k, first] of copies[0].entries()) {
                    result.push({
                        node: first.node,
                        body: {
                            kind: 'boolean',
                            node: child,
                            operation: 'union',
                            operands: copies.flatMap((copy) => (copy[k] ? [copy[k].body] : []))
                        }
                    });
                }
            } else if (!ghost && isWrap(child)) {
                // Drawn as the server makes it; its child's body stands in.
                const inner = operands(d, child.id, depth + 1, path);
                if (inner.length)
                    result.push({
                        node: child,
                        body: { kind: 'boolean', node: child, operation: 'union', operands: inner }
                    });
            } else if (!ghost && child.kind === 'boolean') {
                const inner = operands(d, child.id, depth + 1, path);
                if (!inner.length || (child.operation === 'subtract' && !isFirst(d, child, inner)))
                    continue;
                result.push({
                    node: child,
                    body: {
                        kind: 'boolean',
                        node: child,
                        operation: child.operation,
                        operands: inner
                    }
                });
            }
        }
        return result;
    };
    // A subtract's body is its first child: disabled, it fills nothing.
    const isFirst = (d: ProjectDetails, node: BooleanInfo, inner: Body[]) => {
        const first = children(d, node.id)[0];
        if (!first || !first.enabled) return false;
        const id = inner[0].kind === 'object' ? inner[0].object.id : inner[0].node.id;
        return id === first.id;
    };
    return visit(details, null, 0, [], ghosts);
}

/**
 * The graded nodes' fields by copy: for each copy path (its index in each
 * copy node around, as JSON), the nodes it swaps and their fields there.
 */
function copySwaps(details: ProjectDetails): Map<string, Map<number, Partial<NodeInfo>>> {
    const swaps = new Map<string, Map<number, Partial<NodeInfo>>>();
    for (const graded of details.graded_copies ?? []) {
        for (const { index, ...fields } of graded.copies) {
            const key = JSON.stringify(index);
            let swap = swaps.get(key);
            if (!swap) swaps.set(key, (swap = new Map()));
            swap.set(graded.id, fields as Partial<NodeInfo>);
        }
    }
    return swaps;
}

/** `body` moved by `map`, after any copy it already is; as it is for `null`. */
function copied(body: Body, map: Affine3 | null): Body {
    if (!map) return body;
    if (body.kind === 'object')
        return { ...body, copy: body.copy ? compose3(map, body.copy) : map };
    return { ...body, operands: body.operands.map((operand) => copied(operand, map)) };
}

/** Where a body's object is drawn: its world map, then its copy's. */
export function leafWorld3(
    details: ProjectDetails,
    leaf: Extract<Body, { kind: 'object' }>
): Affine3 | null {
    const world = objectWorld3(leaf.details ?? details, leaf.object);
    return world && (leaf.copy ? compose3(leaf.copy, world) : world);
}

/** [`leafWorld3`] in the x–z plane, for 2D projects. */
export function leafWorld(
    details: ProjectDetails,
    leaf: Extract<Body, { kind: 'object' }>
): Affine | null {
    const world = objectWorld(leaf.details ?? details, leaf.object);
    return world && (leaf.copy ? compose(planeMap(leaf.copy), world) : world);
}

/** A body's objects with their copies. */
export function bodyCopies(body: Body): Extract<Body, { kind: 'object' }>[] {
    return body.kind === 'object' ? [body] : body.operands.flatMap(bodyCopies);
}

/** A body's objects. */
export function bodyLeaves(body: Body): ObjectInfo[] {
    return body.kind === 'object' ? [body.object] : body.operands.flatMap(bodyLeaves);
}

function join(boxes: Bounds[]): Bounds | null {
    if (!boxes.length) return null;
    return {
        x: [Math.min(...boxes.map((b) => b.x[0])), Math.max(...boxes.map((b) => b.x[1]))],
        z: [Math.min(...boxes.map((b) => b.z[0])), Math.max(...boxes.map((b) => b.z[1]))]
    };
}

function meet(boxes: Bounds[]): Bounds | null {
    if (!boxes.length) return null;
    return {
        x: [Math.max(...boxes.map((b) => b.x[0])), Math.min(...boxes.map((b) => b.x[1]))],
        z: [Math.max(...boxes.map((b) => b.z[0])), Math.min(...boxes.map((b) => b.z[1]))]
    };
}

/**
 * A 2D body's bounds where it is, as the model takes them: a union's
 * operands' together, an intersection's overlap, a subtraction's body's.
 * `null` while a field has no value.
 */
export function bodyBounds(details: ProjectDetails, body: Body): Bounds | null {
    if (body.kind === 'object') {
        const form = outline(body.object.shape);
        const world = leafWorld(details, body);
        return form && world ? outlineBounds(placed(form, world)) : null;
    }
    const inner = body.operands.map((operand) => bodyBounds(details, operand));
    if (inner.some((bounds) => !bounds)) return null;
    const boxes = inner as Bounds[];
    const combined =
        body.operation === 'subtract'
            ? boxes[0]
            : body.operation === 'intersect'
              ? meet(boxes)
              : join(boxes);
    // An offset or a shell reaches out of its child.
    const by = wrapReach(body.node);
    return combined && by
        ? {
              x: [combined.x[0] - by, combined.x[1] + by],
              z: [combined.z[0] - by, combined.z[1] + by]
          }
        : combined;
}

/**
 * The bounds of what a group or boolean holds, in the frame its transform
 * moves (null: every object, where they are); `null` when nothing in it
 * has a place.
 */
export function groupContentBounds(details: ProjectDetails, group: number | null): Bounds | null {
    const frame = group == null ? null : groupWorld(details, group);
    const back = frame ? inverse(frame) : null;
    if (group != null && !back) return null;
    const objects =
        group == null ? details.geometry.filter(isObject) : descendants(details, group).objects;
    return join(
        objects.flatMap((object) => {
            const form = outline(object.shape);
            const world = objectWorld(details, object);
            if (!form || !world) return [];
            return [outlineBounds(placed(form, back ? compose(back, world) : world))];
        })
    );
}

/** The bounds of an object's shape in its own frame, before its transform. */
export function shapeBounds(object: ObjectInfo): Bounds | null {
    const form = outline(object.shape);
    return form && outlineBounds(form);
}

export const middle = (bounds: Bounds): [number, number] => [
    (bounds.x[0] + bounds.x[1]) / 2,
    (bounds.z[0] + bounds.z[1]) / 2
];
