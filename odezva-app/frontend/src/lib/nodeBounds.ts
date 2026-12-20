import type { ProjectDetails } from '$lib/generated/editor/models';
import { isObject, type ObjectInfo } from '$lib/nodes';
import { descendants } from '$lib/tree';
import { objectWorld } from '$lib/transform';
import { outline, outlineBounds, placed } from '$lib/shapes';
import { objectWorld3, placedBounds, solid, solidBounds } from '$lib/solids';

/** A box along named axes, in project length units. */
export type AxisBox = { axes: string[]; min: number[]; max: number[] };

/**
 * The box around a solid or shape where the model puts it, or around every
 * one a group or boolean holds; `null` in 1D, for other nodes, and while a
 * field has no value. Copies a copy node adds are not in it.
 */
export function nodeBox(details: ProjectDetails, id: number): AxisBox | null {
    const dimension = details.domain.dimension;
    if (dimension === 'one') return null;
    const node = details.geometry.find((entry) => entry.id === id);
    if (!node) return null;
    const objects: ObjectInfo[] = isObject(node)
        ? [node]
        : node.kind === 'group' || node.kind === 'boolean'
          ? descendants(details, id).objects.filter((object) => object.enabled)
          : [];
    if (!objects.length) return null;
    const boxes: number[][][] = [];
    for (const object of objects) {
        if (dimension === 'three') {
            const shape = solid(object.shape);
            const world = objectWorld3(details, object);
            if (!shape || !world) return null;
            const { min, max } = placedBounds(solidBounds(shape), world);
            boxes.push([[...min], [...max]]);
        } else {
            const form = outline(object.shape);
            const world = objectWorld(details, object);
            if (!form || !world) return null;
            const bounds = outlineBounds(placed(form, world));
            boxes.push([
                [bounds.x[0], bounds.z[0]],
                [bounds.x[1], bounds.z[1]]
            ]);
        }
    }
    const axes = dimension === 'three' ? ['x', 'y', 'z'] : ['x', 'z'];
    return {
        axes,
        min: axes.map((_, i) => Math.min(...boxes.map((box) => box[0][i]))),
        max: axes.map((_, i) => Math.max(...boxes.map((box) => box[1][i])))
    };
}
