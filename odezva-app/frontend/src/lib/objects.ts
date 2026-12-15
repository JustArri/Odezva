import * as api from '$lib/generated/api';
import { ok } from '$lib/api/fetch';
import type { ObjectInfo, ProjectDetails } from '$lib/generated/models';
import { objectSpans } from '$lib/geometry';
import { freshName } from '$lib/materials';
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

export async function appendObject(projectId: string, details: ProjectDetails): Promise<number> {
    const spans = objectSpans(details);
    const last = spans.reduce<(typeof spans)[number] | null>(
        (best, span) => (!best || span.end > best.end ? span : best),
        null
    );
    const start = last ? last.end : 0;
    const width = last ? last.end - last.start : 10;
    const created = ok(
        await api.createObject(projectId, {
            name: freshName('object', details.objects),
            material: defaultMaterial(details),
            shape: {
                type: 'interval',
                start: formatNumber(start),
                end: formatNumber(start + width)
            }
        })
    );
    return created.data.id;
}

// The new part keeps the original end expression, so a parametric end stays parametric.
export async function splitObject(
    projectId: string,
    details: ProjectDetails,
    target: ObjectInfo,
    at: string
): Promise<number> {
    const end = target.shape.end.expression;
    ok(
        await api.updateObject(projectId, target.id, {
            shape: { type: 'interval', start: target.shape.start.expression, end: at }
        })
    );
    const created = ok(
        await api.createObject(projectId, {
            name: nextName(target.name, details.objects),
            material: target.material,
            shape: { type: 'interval', start: at, end }
        })
    );
    return created.data.id;
}

function nextName(name: string, taken: { name: string }[]): string {
    const base = name.replace(/\s+\d+$/, '');
    const names = new Set(taken.map((entry) => entry.name));
    for (let n = 2; ; n += 1) {
        if (!names.has(`${base} ${n}`)) return `${base} ${n}`;
    }
}

export async function confirmDeleteObject(projectId: string, target: ObjectInfo): Promise<boolean> {
    const answer = await ask(`Delete object ‘${target.name}’?`, 'This cannot be undone.', [
        { label: 'Delete', value: 'delete', tone: 'danger' }
    ]);
    if (answer !== 'delete') return false;
    ok(await api.deleteObject(projectId, target.id));
    return true;
}
