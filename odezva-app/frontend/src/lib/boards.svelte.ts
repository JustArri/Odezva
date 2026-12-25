/**
 * KiCad boards as the GUI shows them: each board node's view, fetched once
 * per file and stackup and kept by project, node, file hash and its
 * layers' thicknesses.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { BoardView, ProjectDetails } from '$lib/generated/editor/models';
import { drawnBoardOf, isBoard, type BoardInfo } from '$lib/boards';
import { useBoardViews } from '$lib/conductors';
import { useBoardAnchors } from '$lib/anchors';

const views = $state<Record<string, BoardView | 'loading' | { error: string }>>({});
/**
 * Each board node's last fetched view, by project and node, shown while an
 * edit's view loads, so that the views don't blank on every edit.
 */
const latest = $state<Record<string, BoardView>>({});
const nodeKey = (details: ProjectDetails, node: BoardInfo) => `${details.id}/${node.id}`;

/** Every node inside `id`, depth first. */
function inside(details: ProjectDetails, id: number, depth = 0): ProjectDetails['geometry'] {
    if (depth > details.geometry.length) return [];
    return details.geometry
        .filter((entry) => entry.parent === id)
        .flatMap((entry) => [entry, ...inside(details, entry.id, depth + 1)]);
}

// Its layers' thicknesses move them, so they are part of the key; a drawn
// board changes with anything in it.
const key = (details: ProjectDetails, node: BoardInfo) =>
    !node.source
        ? `${details.id}/${node.id}/drawn/${JSON.stringify([
              node.outline,
              node.clearance,
              inside(details, node.id),
              details.footprints.map((f) => [f.name, f.source])
          ])}`
        : `${details.id}/${node.id}/${node.source}/${JSON.stringify(
              details.geometry
                  .filter((child) => child.parent === node.id && child.kind === 'board_layer')
                  .map((child) => [
                      child.name,
                      child.kind === 'board_layer' ? (child.thickness?.value ?? null) : null
                  ])
          )}`;

/** Fetches the views of the project's boards not fetched yet. Call from an effect. */
export function loadBoards(details: ProjectDetails) {
    for (const node of details.geometry.filter(isBoard)) {
        const k = key(details, node);
        if (views[k] !== undefined) continue;
        views[k] = 'loading';
        api.boardView(details.id, node.id)
            .then((response) => {
                const view = ok(response).data;
                views[k] = view;
                latest[nodeKey(details, node)] = view;
            })
            .catch((error) => (views[k] = { error: String(error?.message ?? error) }));
    }
}

/** A board node's view, once fetched; its last one while it loads. */
export function boardView(details: ProjectDetails, node: BoardInfo): BoardView | null {
    const view = views[key(details, node)];
    if (view === 'loading') return latest[nodeKey(details, node)] ?? null;
    return view && !('error' in view) ? view : null;
}

/** Whether a board node's view for the project as it is now is still loading. */
export function boardLoading(details: ProjectDetails, node: BoardInfo): boolean {
    return views[key(details, node)] === 'loading';
}

/** Why a board's view could not be had, if it could not. */
export function boardError(details: ProjectDetails, node: BoardInfo): string | null {
    const view = views[key(details, node)];
    return view && view !== 'loading' && 'error' in view ? view.error : null;
}

// Conductors draw boards' copper from these views.
useBoardViews(boardView);
// Anchors find boards' pads, and drawn copper's and vias' ends, in them.
useBoardAnchors((details, node) => {
    if (isBoard(node))
        return (
            boardView(details, node)?.anchors.map(({ name, point }) => ({
                name,
                point: point as [number, number, number],
                face: null
            })) ?? null
        );
    const board = drawnBoardOf(details, node);
    if (!board) return null;
    return (boardView(details, board)?.drawn?.features ?? [])
        .filter((feature) => feature.node === node.id)
        .map(({ name, point }) => ({
            name,
            point: point as [number, number, number],
            face: null
        }));
});
