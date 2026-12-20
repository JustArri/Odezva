/**
 * Geometry tags as the GUI shows them: each node's own, read from the
 * project, and the `layer:` and `net:` tags of boards' content, fetched
 * from the editor again when a board's file changes.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { ProjectDetails, TagInfo } from '$lib/generated/editor/models';
import { isBoard } from '$lib/boards';
import { tagsFrom } from '$lib/tags';

/** The boards' tags by project, with the boards they were fetched for. */
const boardTags = $state<Record<string, { key: string; tags: TagInfo[] }>>({});
const pending = new Set<string>();

const boardsKey = (details: ProjectDetails) =>
    details.geometry
        .filter(isBoard)
        .map((node) => `${node.id}:${node.source}`)
        .join(',');

/** Fetches the boards' tags when the boards changed since. Call from an effect. */
export function loadTags(details: ProjectDetails) {
    const key = boardsKey(details);
    if (boardTags[details.id]?.key === key || pending.has(`${details.id}/${key}`)) return;
    if (!key) {
        boardTags[details.id] = { key, tags: [] };
        return;
    }
    pending.add(`${details.id}/${key}`);
    api.geometryTags(details.id)
        .then((response) => {
            const tags = ok(response)
                .data.filter((info) => info.boards.length)
                .map((info) => ({ ...info, nodes: [] }));
            boardTags[details.id] = { key, tags };
        })
        .catch(() => {})
        .finally(() => pending.delete(`${details.id}/${key}`));
}

/** Every tag, in order, with the nodes that carry it and the boards whose content does. */
export const tagsOf = (details: ProjectDetails): TagInfo[] =>
    tagsFrom(details, boardTags[details.id]?.tags ?? []);
