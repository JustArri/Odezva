/**
 * Beveled booleans' surfaces as the server computes them, refetched after
 * edits; the last one stays drawn while the next loads.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { BevelView, ProjectDetails } from '$lib/generated/editor/models';
import { useBevelViews } from '$lib/booleanBevels';
import type { BooleanInfo } from '$lib/nodes';

// Raw: a surface holds hundreds of thousands of numbers, which a deep
// state would wrap one by one, freezing the page on every redraw.
let views = $state.raw<Record<string, BevelView | { error: string }>>({});
let generation = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

const key = (projectId: string, node: BooleanInfo) => `${projectId}/${node.id}`;

/** Fetches the surfaces of the project's beveled booleans, a moment after the last edit. Call from an effect that reads what they depend on. */
export function loadBevels(details: ProjectDetails) {
    const beveled = details.geometry.filter(
        (node): node is BooleanInfo => node.kind === 'boolean' && !!node.bevels?.length
    );
    const mine = ++generation;
    clearTimeout(timer);
    if (!beveled.length) return;
    timer = setTimeout(() => {
        for (const node of beveled) {
            const k = key(details.id, node);
            api.bevelView(details.id, node.id)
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

/** A beveled boolean's surface, once fetched. */
export function bevelView(details: ProjectDetails, node: BooleanInfo): BevelView | null {
    const view = views[key(details.id, node)];
    return view && !('error' in view) ? view : null;
}

/** Why a beveled boolean's surface could not be had, or the issues its bevels have. */
export function bevelProblems(details: ProjectDetails, node: BooleanInfo): string[] {
    const view = views[key(details.id, node)];
    if (!view) return [];
    return 'error' in view ? [view.error] : view.issues;
}

useBevelViews(bevelView);
