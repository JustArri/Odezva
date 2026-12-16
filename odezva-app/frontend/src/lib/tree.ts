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

/** The tree as rows: each group then what is in it, groups first; collapsed groups hide theirs. */
export function treeRows(details: ProjectDetails, collapsed: Set<number>): Row[] {
    const rows: Row[] = [];
    const visit = (parent: number | null, depth: number) => {
        for (const group of groupsOf(details).filter(
            (entry) => (entry.parent ?? null) === parent
        )) {
            const inside = descendants(details, group.id);
            rows.push({
                kind: 'group',
                item: group,
                depth,
                size: inside.objects.length + inside.groups.length
            });
            if (!collapsed.has(group.id)) visit(group.id, depth + 1);
        }
        for (const object of details.geometry.filter((entry) => (entry.parent ?? null) === parent))
            rows.push({ kind: 'object', item: object, depth });
    };
    visit(null, 0);
    return rows;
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
