/**
 * Bevels of the edges a boolean makes: the faces its operands offer, named
 * as the server takes them, `plate.z_max` or `holes/via.side`.
 */

import type {
    BooleanBevelExprInfo,
    BooleanBevelString,
    BevelView,
    NodeInfo,
    ProjectDetails
} from '$lib/generated/editor/models';
import { isObject, type BooleanInfo } from '$lib/nodes';

/** The faces a shape names for bevels: flat ones and a cylinder's sides. */
export function shapeFaces(node: NodeInfo): string[] {
    if (!isObject(node)) return [];
    const shape = node.shape;
    switch (shape.type) {
        case 'box':
            return ['x_min', 'x_max', 'y_min', 'y_max', 'z_min', 'z_max'];
        case 'cylinder':
            return shape.inner_radius
                ? ['side', 'inner', 'start', 'end']
                : ['side', 'start', 'end'];
        case 'cone':
        case 'extrusion':
            return ['start', 'end'];
        default:
            return [];
    }
}

/** Every face of the objects below `boolean`, by their paths from it. */
export function bevelFaces(details: ProjectDetails, boolean: BooleanInfo): string[] {
    const byId = new Map(details.geometry.map((node) => [node.id, node]));
    const pathFrom = (node: NodeInfo): string | null => {
        const names = [node.name];
        const seen = new Set<number>([node.id]);
        for (let up = byId.get(node.parent ?? -1); up; up = byId.get(up.parent ?? -1)) {
            if (up.id === boolean.id) return names.reverse().join('/');
            if (seen.has(up.id)) return null;
            seen.add(up.id);
            names.push(up.name);
        }
        return null;
    };
    return details.geometry.flatMap((node) => {
        const path = shapeFaces(node).length ? pathFrom(node) : null;
        return path == null ? [] : shapeFaces(node).map((face) => `${path}.${face}`);
    });
}

/** A boolean's bevels as sources, to edit and send back whole. */
export const bevelSources = (bevels: BooleanBevelExprInfo[] | undefined): BooleanBevelString[] =>
    (bevels ?? []).map((bevel) => ({
        between: [...bevel.between],
        ...(bevel.fillet ? { fillet: bevel.fillet.expression } : {}),
        ...(bevel.chamfer ? { chamfer: bevel.chamfer.expression } : {})
    }));

/** A first bevel to add: the first two faces offered, of a fillet. */
export function newBevel(faces: string[], size: string): BooleanBevelString {
    const [a = '', b = ''] = faces;
    // Prefer two faces of different operands: an edge the boolean makes.
    const operand = (face: string) => face.slice(0, face.lastIndexOf('.'));
    const other = faces.find((face) => operand(face) !== operand(a)) ?? b;
    return { between: [a, other], fillet: size };
}

let bevelView: (details: ProjectDetails, node: BooleanInfo) => BevelView | null = () => null;

/** Lets the canvas look up fetched bevel surfaces; set by `booleanBevels.svelte.ts`. */
export function useBevelViews(lookup: typeof bevelView) {
    bevelView = lookup;
}

/** A beveled boolean's fetched surface, if any. */
export const beveledSurface = (details: ProjectDetails, node: BooleanInfo) =>
    node.bevels?.length ? bevelView(details, node) : null;
