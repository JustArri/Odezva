import type { GroupInfo, ObjectInfo, ProjectDetails } from '$lib/generated/editor/models';
import { ancestors, compose, groupWorld, inverse, objectWorld } from '$lib/transform';
import { outline, outlineBounds, placed, type Bounds } from '$lib/shapes';

export type Row =
    | { kind: 'group'; item: GroupInfo; depth: number; size: number }
    | { kind: 'object'; item: ObjectInfo; depth: number };

const groupsOf = (details: ProjectDetails) => details.groups ?? [];

/** Whether `group` is `within` or inside it. */
export function isInside(
    details: ProjectDetails,
    group: number | null | undefined,
    within: number
) {
    return ancestors(details, group).some((entry) => entry.id === within);
}

/** What is inside a group, at any depth. */
export function descendants(details: ProjectDetails, group: number) {
    return {
        groups: groupsOf(details).filter(
            (entry) => entry.id !== group && isInside(details, entry.id, group)
        ),
        objects: details.geometry.filter((object) => isInside(details, object.parent, group))
    };
}

export type Child = { kind: 'group'; item: GroupInfo } | { kind: 'object'; item: ObjectInfo };

/** What is directly in `parent` (null: the top), in the list's order: the last in front. */
export function children(details: ProjectDetails, parent: number | null): Child[] {
    const inside = (entry: { parent?: number | null }) => (entry.parent ?? null) === parent;
    return [
        ...groupsOf(details)
            .filter(inside)
            .map((item): Child => ({ kind: 'group', item })),
        ...details.geometry.filter(inside).map((item): Child => ({ kind: 'object', item }))
    ].sort((a, b) => a.item.index - b.item.index);
}

/** The tree as rows, in the list's order; collapsed groups hide theirs. */
export function treeRows(details: ProjectDetails, collapsed: Set<number>): Row[] {
    const rows: Row[] = [];
    const visit = (parent: number | null, depth: number) => {
        for (const child of children(details, parent)) {
            if (child.kind === 'object') {
                rows.push({ kind: 'object', item: child.item, depth });
                continue;
            }
            const inside = descendants(details, child.item.id);
            rows.push({
                kind: 'group',
                item: child.item,
                depth,
                size: inside.objects.length + inside.groups.length
            });
            if (!collapsed.has(child.item.id)) visit(child.item.id, depth + 1);
        }
    };
    visit(null, 0);
    return rows;
}

/** Every object in the tree's order, depth first: the last in front, as the model has it. */
export function treeOrder(details: ProjectDetails): ObjectInfo[] {
    const result: ObjectInfo[] = [];
    const visit = (parent: number | null, depth: number) => {
        if (depth > groupsOf(details).length) return;
        for (const child of children(details, parent)) {
            if (child.kind === 'object') result.push(child.item);
            else visit(child.item.id, depth + 1);
        }
    };
    visit(null, 0);
    return result;
}

function union(boxes: Bounds[]): Bounds | null {
    if (!boxes.length) return null;
    return {
        x: [Math.min(...boxes.map((b) => b.x[0])), Math.max(...boxes.map((b) => b.x[1]))],
        z: [Math.min(...boxes.map((b) => b.z[0])), Math.max(...boxes.map((b) => b.z[1]))]
    };
}

/**
 * The bounds of what a group holds, in the frame its transform moves (null:
 * every object, where they are); `null` when nothing in it has a place.
 */
export function groupContentBounds(details: ProjectDetails, group: number | null): Bounds | null {
    const frame = group == null ? null : groupWorld(details, group);
    const back = frame ? inverse(frame) : null;
    if (group != null && !back) return null;
    const objects = group == null ? details.geometry : descendants(details, group).objects;
    return union(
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
