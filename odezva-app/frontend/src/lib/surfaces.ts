/**
 * The surfaces the server makes, which the canvases draw in place of their
 * own: of offsets, shells, lofts, and booleans with bevels or one of those
 * in them.
 */

import type { NodeInfo, ProjectDetails, SurfaceView } from '$lib/generated/editor/models';
import { isObject, isWrap } from '$lib/nodes';

/**
 * The faces a shell may leave open, of its one child: a box's, or the
 * caps of a cylinder, a cone, an extrude or a revolve short of a turn.
 */
export function openFaces(details: ProjectDetails, shell: NodeInfo): string[] {
    const inside = details.geometry.filter((node) => node.parent === shell.id);
    if (inside.length !== 1) return [];
    const [child] = inside;
    if (child.kind === 'extrude') return ['start', 'end'];
    if (child.kind === 'revolve')
        return child.start_angle && child.end_angle ? ['start', 'end'] : [];
    if (!isObject(child)) return [];
    switch (child.shape.type) {
        case 'box':
            return ['x_min', 'x_max', 'y_min', 'y_max', 'z_min', 'z_max'];
        case 'cylinder':
        case 'cone':
            return ['start', 'end'];
        case 'tube':
            return child.shape.ends === 'flat' ? ['start', 'end'] : [];
        default:
            return [];
    }
}

let surfaceView: (details: ProjectDetails, node: NodeInfo) => SurfaceView | null = () => null;

/** Lets the canvases look up fetched surfaces; set by `surfaces.svelte.ts`. */
export function useSurfaceViews(lookup: typeof surfaceView) {
    surfaceView = lookup;
}

/**
 * Whether the server makes a node's surface: an offset's, a shell's, a
 * loft's, or a boolean's with bevels or one of those inside it.
 */
export function serverDrawn(details: ProjectDetails, node: NodeInfo): boolean {
    if (isWrap(node) || node.kind === 'loft') return true;
    if (node.kind !== 'boolean') return false;
    if (node.bevels?.length) return true;
    const byId = new Map(details.geometry.map((n) => [n.id, n]));
    return details.geometry.some((inner) => {
        if (!isWrap(inner) && inner.kind !== 'loft') return false;
        const seen = new Set<number>();
        for (let up = byId.get(inner.parent ?? -1); up && !seen.has(up.id); ) {
            if (up.id === node.id) return true;
            seen.add(up.id);
            up = byId.get(up.parent ?? -1);
        }
        return false;
    });
}

/** A node's fetched surface, if the server makes it. */
export const serverSurface = (details: ProjectDetails, node: NodeInfo) =>
    serverDrawn(details, node) ? surfaceView(details, node) : null;
