import type { ObjectInfo, ProjectDetails } from '$lib/generated/editor/models';
import { objects, type Target } from '$lib/edits';
import { grouped } from '$lib/state/history.svelte';
import { interval, objectSpans, zRange } from '$lib/geometry';
import { freshName } from '$lib/materials';
import { extent2d, shapeIn } from '$lib/shapes';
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

export async function appendObject(target: Target, details: ProjectDetails): Promise<number> {
    if (details.domain.dimension === 'two') {
        // To the right of what is there, as tall as it.
        const extent = extent2d(details);
        const [x0, z0, z1] = extent
            ? [extent.box.x[1], extent.box.z[0], extent.box.z[1]]
            : [0, 0, 10];
        const width = extent ? Math.max(extent.box.x[1] - extent.box.x[0], z1 - z0) / 2 : 10;
        return objects.create(target, {
            name: freshName('object', details.geometry),
            material: defaultMaterial(details),
            shape: shapeIn('box', [x0, x0 + width], [z0, z1])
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
