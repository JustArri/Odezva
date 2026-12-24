/**
 * The surfaces the server makes, refetched after edits: of offsets, shells
 * and booleans with bevels or either in them. The last one stays drawn
 * while the next loads.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { NodeInfo, ProjectDetails, SurfaceView } from '$lib/generated/editor/models';
import { serverDrawn, useSurfaceViews } from '$lib/surfaces';

// Raw: a surface holds hundreds of thousands of numbers, which a deep
// state would wrap one by one, freezing the page on every redraw.
let views = $state.raw<Record<string, SurfaceView | { error: string }>>({});
let generation = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

const key = (projectId: string, node: NodeInfo) => `${projectId}/${node.id}`;

/** Fetches the surfaces the server makes, a moment after the last edit. Call from an effect that reads what they depend on. */
export function loadSurfaces(details: ProjectDetails) {
    const drawn = details.geometry.filter((node) => serverDrawn(details, node));
    const mine = ++generation;
    clearTimeout(timer);
    if (!drawn.length) return;
    timer = setTimeout(() => {
        for (const node of drawn) {
            const k = key(details.id, node);
            api.surfaceView(details.id, node.id)
                .then((response) => {
                    if (mine === generation) views = { ...views, [k]: ok(response).data };
                })
                .catch((error) => {
                    if (mine === generation)
                        views = { ...views, [k]: { error: String(error?.message ?? error) } };
                });
        }
    }, 250);
}

/** A node's surface from the server, once fetched. */
export function surfaceView(details: ProjectDetails, node: NodeInfo): SurfaceView | null {
    const view = views[key(details.id, node)];
    return view && !('error' in view) ? view : null;
}

/** Why a node's surface could not be had, or the issues it has. */
export function surfaceProblems(details: ProjectDetails, node: NodeInfo): string[] {
    const view = views[key(details.id, node)];
    if (!view) return [];
    return 'error' in view ? [view.error] : view.issues;
}

useSurfaceViews(surfaceView);
