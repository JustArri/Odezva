/**
 * KiCad boards as the GUI shows them: each board node's view, fetched once
 * per file and kept by project, node and file hash.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { BoardView, ProjectDetails } from '$lib/generated/editor/models';
import { isBoard, type BoardInfo } from '$lib/boards';
import { useBoardViews } from '$lib/conductors';
import { useBoardAnchors } from '$lib/anchors';

const views = $state<Record<string, BoardView | 'loading' | { error: string }>>({});

const key = (projectId: string, node: BoardInfo) => `${projectId}/${node.id}/${node.source}`;

/** Fetches the views of the project's boards not fetched yet. Call from an effect. */
export function loadBoards(details: ProjectDetails) {
    for (const node of details.geometry.filter(isBoard)) {
        const k = key(details.id, node);
        if (views[k] !== undefined) continue;
        views[k] = 'loading';
        api.boardView(details.id, node.id)
            .then((response) => (views[k] = ok(response).data))
            .catch((error) => (views[k] = { error: String(error?.message ?? error) }));
    }
}

/** A board node's view, once fetched. */
export function boardView(details: ProjectDetails, node: BoardInfo): BoardView | null {
    const view = views[key(details.id, node)];
    return view && view !== 'loading' && !('error' in view) ? view : null;
}

/** Why a board's view could not be had, if it could not. */
export function boardError(details: ProjectDetails, node: BoardInfo): string | null {
    const view = views[key(details.id, node)];
    return view && view !== 'loading' && 'error' in view ? view.error : null;
}

// Conductors draw boards' copper from these views.
useBoardViews(boardView);
// Anchors find boards' pads in them.
useBoardAnchors((details, node) =>
    isBoard(node)
        ? (boardView(details, node)?.anchors.map(({ name, point }) => ({
              name,
              point: point as [number, number, number],
              face: null
          })) ?? null)
        : null
);
