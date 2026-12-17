import type { GroupInfo, ObjectInfo, ProjectDetails } from '$lib/generated/editor/models';
import { groups, objects, type Target } from '$lib/edits';
import { grouped } from '$lib/state/history.svelte';
import { interval, objectSpans, zRange } from '$lib/geometry';
import { freshName } from '$lib/materials';
import { shapeIn } from '$lib/shapes';
import { descendants, groupContentBounds } from '$lib/tree';
import { ask } from '$lib/state/dialog.svelte';
import { formatNumber } from '$lib/units';

export function defaultMaterial(details: ProjectDetails): number {
    const own = details.materials.filter((material) => !material.builtin);
    const pick =
        own.at(-1) ??
        details.materials.find((material) => material.builtin === 'pec') ??
        details.materials[0];
    return pick.id;
}

/** Adds an object to `parent` (null: the top), after what is there. */
export async function appendObject(
    target: Target,
    details: ProjectDetails,
    parent: number | null = null
): Promise<number> {
    const box = groupContentBounds(details, parent);
    if (details.domain.dimension === 'three') {
        // A cube beside what is there along x.
        const x0 = box ? box.x[1] : 0;
        const at = (value: number) => formatNumber(value);
        return objects.create(target, {
            name: freshName('object', details.geometry),
            material: defaultMaterial(details),
            shape: {
                type: 'box',
                min: { x: at(x0), y: '0', z: '0' },
                max: { x: at(x0 + 10), y: '10', z: '10' }
            },
            parent
        });
    }
    if (details.domain.dimension === 'two') {
        // To the right of what is there, as tall as it.
        const [x0, z0, z1] = box ? [box.x[1], box.z[0], box.z[1]] : [0, 0, 10];
        const width = box ? Math.max(box.x[1] - box.x[0], z1 - z0) / 2 || 10 : 10;
        return objects.create(target, {
            name: freshName('object', details.geometry),
            material: defaultMaterial(details),
            shape: shapeIn('box', [x0, x0 + width], [z0, z1 > z0 ? z1 : z0 + width]),
            parent
        });
    }
    if (parent != null) {
        const [start, end] = box ? box.z : [0, 10];
        const width = end - start || 10;
        return objects.create(target, {
            name: freshName('object', details.geometry),
            material: defaultMaterial(details),
            shape: interval(formatNumber(end), formatNumber(end + width)),
            parent
        });
    }
    const spans = objectSpans(details);
    const last = spans.reduce<(typeof spans)[number] | null>(
        (best, span) => (!best || span.end > best.end ? span : best),
        null
    );
    const start = last ? last.end : 0;
    const width = last ? last.end - last.start : 10;
    return objects.create(target, {
        name: freshName('object', details.geometry),
        material: defaultMaterial(details),
        shape: interval(formatNumber(start), formatNumber(start + width))
    });
}

// The new part keeps the original end expression, so a parametric end stays parametric.
export function splitObject(
    project: Target,
    details: ProjectDetails,
    target: ObjectInfo,
    at: string
): Promise<number> {
    const range = zRange(target.shape);
    const start = range.start.expression;
    const end = range.end.expression;
    const name = nextName(target.name, details.geometry);
    return grouped(project.id, `split ‘${target.name}’`, async () => {
        await objects.update(project, target.id, { shape: interval(start, at) });
        return objects.create(project, {
            name,
            material: target.material,
            shape: interval(at, end)
        });
    });
}

function nextName(name: string, taken: { name: string }[]): string {
    const base = name.replace(/\s+\d+$/, '');
    const names = new Set(taken.map((entry) => entry.name));
    for (let n = 2; ; n += 1) {
        if (!names.has(`${base} ${n}`)) return `${base} ${n}`;
    }
}

export async function confirmDeleteObject(project: Target, target: ObjectInfo): Promise<boolean> {
    const answer = await ask(`Delete object ‘${target.name}’?`, 'Undo brings it back.', [
        { label: 'Delete', value: 'delete', tone: 'danger' }
    ]);
    if (answer !== 'delete') return false;
    await objects.remove(project, target.id);
    return true;
}

/** Adds an empty group to `parent` (null: the top). */
export function appendGroup(
    target: Target,
    details: ProjectDetails,
    parent: number | null = null
): Promise<number> {
    return groups.create(target, { name: freshName('group', details.groups), parent });
}

/** Deletes a group, after asking; with what is in it when it holds anything. */
export async function confirmDeleteGroup(project: Target, target: GroupInfo): Promise<boolean> {
    const details = project.details!;
    const inside = descendants(details, target.id);
    const count = inside.objects.length + inside.groups.length;
    const answer = await ask(
        `Delete group ‘${target.name}’${count ? ' and what is in it' : ''}?`,
        count
            ? `${inside.objects.length} objects and ${inside.groups.length} groups go with it. Undo brings them back.`
            : 'Undo brings it back.',
        [{ label: 'Delete', value: 'delete', tone: 'danger' }]
    );
    if (answer !== 'delete') return false;
    await grouped(project.id, `delete group ‘${target.name}’`, async () => {
        for (const object of inside.objects) await objects.remove(project, object.id);
        // Innermost first, so each group is empty when it goes.
        const depth = (group: GroupInfo) => descendants(details, group.id).groups.length;
        for (const group of [...inside.groups].sort((a, b) => depth(a) - depth(b)))
            await groups.remove(project, group.id);
        await groups.remove(project, target.id);
    });
    return true;
}
