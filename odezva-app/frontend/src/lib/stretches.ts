import type { NodeCopy, NodeInfo, ProjectDetails } from '$lib/generated/editor/models';

/** A node with its sampled shape or profile in place of the stored one. */
function withSamples<T extends NodeInfo | NodeCopy>(node: T): T {
    if (!node.sampled) return node;
    return node.kind === 'sheet'
        ? { ...node, profile: node.sampled }
        : { ...node, shape: node.sampled };
}

/**
 * The details to draw: each shape or profile with stretches as its points,
 * which only the editor can sample. Forms keep the stored ones.
 */
export function drawn(details: ProjectDetails): ProjectDetails {
    const graded = details.graded_copies ?? [];
    if (
        !details.geometry.some((n) => n.sampled) &&
        !graded.some((g) => g.copies.some((c) => c.sampled))
    )
        return details;
    return {
        ...details,
        geometry: details.geometry.map(withSamples),
        graded_copies: graded.map((g) => ({ ...g, copies: g.copies.map(withSamples) }))
    };
}
