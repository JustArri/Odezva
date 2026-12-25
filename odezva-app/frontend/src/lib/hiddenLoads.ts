import type { ProjectDetails } from '$lib/generated/editor/models';
import { isWithin } from '$lib/tree';

/**
 * The project without disabled loads, those `hiddenLoads` names
 * (`elements/3`) and those in a node of `hiddenNodes` or under one.
 */
export function withoutHidden(
    details: ProjectDetails,
    hiddenLoads: string[],
    hiddenNodes: number[],
    outputs = false
): ProjectDetails {
    const hidden = new Set(hiddenLoads);
    const inHidden = (parent: unknown) =>
        typeof parent === 'number' && hiddenNodes.some((node) => isWithin(details, parent, node));
    const shown =
        (section: string) => (entry: { id: number; enabled?: boolean; parent?: unknown }) =>
            entry.enabled !== false &&
            !hidden.has(`${section}/${entry.id}`) &&
            !inHidden(entry.parent);
    return {
        ...details,
        elements: details.elements.filter(shown('elements')),
        excitations: details.excitations.filter(shown('excitations')),
        outputs: outputs ? details.outputs.filter(shown('outputs')) : details.outputs
    };
}
