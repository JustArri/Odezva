import type { NodeInfo, Operation, ProjectDetails } from '$lib/generated/editor/models';
import {
    type BooleanInfo,
    type HolderInfo,
    type ObjectInfo,
    holdersOf,
    isObject
} from '$lib/nodes';
import { ancestors, compose, groupWorld, inverse, objectWorld } from '$lib/transform';
import { outline, outlineBounds, placed, type Bounds } from '$lib/shapes';

export type Row =
    | { kind: 'group' | 'boolean'; item: HolderInfo; depth: number; size: number }
    | { kind: 'object'; item: ObjectInfo; depth: number };

/** Whether `node` is `within` or inside it. */
export function isInside(details: ProjectDetails, node: number | null | undefined, within: number) {
    return ancestors(details, node).some((entry) => entry.id === within);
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
export function treeRows(details: ProjectDetails, collapsed: Set<number>): Row[] {
    const rows: Row[] = [];
    const visit = (parent: number | null, depth: number) => {
        if (depth > details.geometry.length) return;
        for (const child of children(details, parent)) {
            if (isObject(child)) {
                rows.push({ kind: 'object', item: child, depth });
                continue;
            }
            const inside = descendants(details, child.id);
            rows.push({
                kind: child.kind,
                item: child,
                depth,
                size: inside.objects.length + inside.holders.length
            });
            if (!collapsed.has(child.id)) visit(child.id, depth + 1);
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
            else visit(child.id, depth + 1);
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
    | { kind: 'object'; object: ObjectInfo }
    | { kind: 'boolean'; node: HolderInfo; operation: Operation; operands: Body[] };

/** A body the model fills, under the object or boolean that fills it. */
export type Drawn = { node: ObjectInfo | BooleanInfo; body: Body };

/**
 * What the model fills, in its order, the later in front: each enabled
 * object or boolean not inside a boolean, as the editor's model flattens
 * the tree. A boolean with nothing to combine is left out.
 */
export function drawnBodies(details: ProjectDetails): Drawn[] {
    const result: Drawn[] = [];
    const limit = details.geometry.length;
    const operands = (parent: number, depth: number): Body[] =>
        depth > limit
            ? []
            : children(details, parent).flatMap((child): Body[] => {
                  if (!child.enabled) return [];
                  if (isObject(child)) return [{ kind: 'object', object: child }];
                  const inner = operands(child.id, depth + 1);
                  if (!inner.length) return [];
                  const operation = child.kind === 'boolean' ? child.operation : 'union';
                  return [{ kind: 'boolean', node: child, operation, operands: inner }];
              });
    const visit = (parent: number | null, depth: number) => {
        if (depth > limit) return;
        for (const child of children(details, parent)) {
            if (!child.enabled) continue;
            if (isObject(child))
                result.push({ node: child, body: { kind: 'object', object: child } });
            else if (child.kind === 'group') visit(child.id, depth + 1);
            else {
                const inner = operands(child.id, depth + 1);
                if (!inner.length || (child.operation === 'subtract' && !isFirst(child, inner)))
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
    };
    // A subtract's body is its first child: disabled, it fills nothing.
    const isFirst = (node: BooleanInfo, inner: Body[]) => {
        const first = children(details, node.id)[0];
        if (!first || !first.enabled) return false;
        const id = inner[0].kind === 'object' ? inner[0].object.id : inner[0].node.id;
        return id === first.id;
    };
    visit(null, 0);
    return result;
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
        const world = objectWorld(details, body.object);
        return form && world ? outlineBounds(placed(form, world)) : null;
    }
    const inner = body.operands.map((operand) => bodyBounds(details, operand));
    if (inner.some((bounds) => !bounds)) return null;
    const boxes = inner as Bounds[];
    if (body.operation === 'subtract') return boxes[0];
    return body.operation === 'intersect' ? meet(boxes) : join(boxes);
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
