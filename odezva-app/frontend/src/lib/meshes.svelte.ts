/**
 * Triangle meshes as the GUI shows them: each mesh node's triangles,
 * fetched once per file and kept by project, node and file hash.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import type { MeshView, ProjectDetails } from '$lib/generated/editor/models';
import { isMesh, useMeshViews, type MeshInfo } from '$lib/meshes';

// Raw, as a mesh's triangles are too many to wrap in a deep state.
let views = $state.raw<Record<string, MeshView | 'loading' | { error: string }>>({});

const key = (projectId: string, node: MeshInfo) => `${projectId}/${node.id}/${node.source}`;

/** Fetches the triangles of the project's meshes not fetched yet. Call from an effect. */
export function loadMeshes(details: ProjectDetails) {
    for (const node of details.geometry.filter(isMesh)) {
        const k = key(details.id, node);
        if (views[k] !== undefined) continue;
        views = { ...views, [k]: 'loading' };
        api.meshView(details.id, node.id)
            .then((response) => (views = { ...views, [k]: ok(response).data }))
            .catch(
                (error) => (views = { ...views, [k]: { error: String(error?.message ?? error) } })
            );
    }
}

/** A mesh node's triangles, once fetched. */
export function meshView(details: ProjectDetails, node: MeshInfo): MeshView | null {
    const view = views[key(details.id, node)];
    return view && view !== 'loading' && !('error' in view) ? view : null;
}

/** Why a mesh's triangles could not be had, if they could not. */
export function meshError(details: ProjectDetails, node: MeshInfo): string | null {
    const view = views[key(details.id, node)];
    return view && view !== 'loading' && 'error' in view ? view.error : null;
}

// The domain's extent counts meshes from these views.
useMeshViews(meshView);
