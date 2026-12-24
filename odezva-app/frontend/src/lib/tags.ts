/** Geometry tags: which nodes have them, and tags as typed. */

import type { ProjectDetails, TagInfo } from '$lib/generated/editor/models';
import { isInside } from '$lib/tree';

/** Every tag, in order, with the nodes, elements, excitations and outputs that carry it. */
export function tagsFrom(details: ProjectDetails): TagInfo[] {
    const tags = new Map<string, TagInfo>();
    const entry = (tag: string) => {
        let info = tags.get(tag);
        if (!info) tags.set(tag, (info = { tag, nodes: [] }));
        return info;
    };
    for (const node of details.geometry)
        for (const tag of node.tags ?? []) entry(tag).nodes.push(node.id);
    for (const section of ['elements', 'excitations', 'outputs'] as const) {
        for (const load of details[section]) {
            for (const tag of load.tags ?? []) {
                const info = entry(tag);
                (info[section] ??= []).push(load.id);
            }
        }
    }
    return [...tags.values()].sort((a, b) => (a.tag < b.tag ? -1 : a.tag > b.tag ? 1 : 0));
}

/** The tag of `tags` that node `id` has through itself or a node it is in, if any. */
export function tagOver(details: ProjectDetails, id: number, tags: string[]): string | null {
    for (const node of details.geometry) {
        for (const tag of node.tags ?? []) {
            if (tags.includes(tag) && within(details, id, node.id)) return tag;
        }
    }
    return null;
}

/** Whether node `id` is of `info`'s tag: it or a node it is in carries it. */
export const isOfTag = (details: ProjectDetails, info: TagInfo, id: number) =>
    info.nodes.some((holder) => within(details, id, holder));

/**
 * Whether a load is of `info`'s tag: it carries it, or the node it sits in
 * is of the tag.
 */
export function isLoadOfTag(
    details: ProjectDetails,
    info: TagInfo,
    section: 'elements' | 'excitations' | 'outputs',
    load: { id: number; parent?: unknown }
) {
    if (info[section]?.includes(load.id)) return true;
    return typeof load.parent === 'number' && isOfTag(details, info, load.parent);
}

/** Whether node `id` is `holder` or inside it; `isInside` starts from a group. */
function within(details: ProjectDetails, id: number, holder: number) {
    if (id === holder) return true;
    const parent = details.geometry.find((node) => node.id === id)?.parent;
    return isInside(details, parent, holder);
}

/** Tags as typed: split at commas, trimmed, the empty and repeated dropped. */
export const parseTags = (text: string) => [
    ...new Set(
        text
            .split(',')
            .map((tag) => tag.trim())
            .filter((tag) => tag !== '')
    )
];
