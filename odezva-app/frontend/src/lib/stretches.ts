import type {
    NodeCopy,
    NodeInfo,
    ProjectDetails,
    VertexExprInfo
} from '$lib/generated/editor/models';

/** A node with its sampled shape, profile or path in place of the stored one. */
function withSamples<T extends NodeInfo | NodeCopy>(node: T): T {
    if (node.kind === 'wire' && node.sampled_path) return { ...node, path: node.sampled_path };
    if (!node.sampled) return node;
    return node.kind === 'sheet'
        ? { ...node, profile: node.sampled }
        : { ...node, shape: node.sampled };
}

const sampled = (node: NodeInfo | NodeCopy) => !!(node.sampled || node.sampled_path);

/**
 * Each entry of a point list where it starts: a stretch, whose coordinates
 * are formulas in `$u`, by its first point in `samples`, the list sampled.
 */
export function entryStarts(
    entries: VertexExprInfo[],
    samples: VertexExprInfo[] | null | undefined
): VertexExprInfo[] {
    if (!samples) return entries;
    let at = 0;
    return entries.map((entry) => {
        const start = at;
        at += entry.u ? (entry.u.segments ?? 32) + 1 : 1;
        return entry.u ? (samples[start] ?? entry) : entry;
    });
}

const fmt = (v: number) => String(Number(v.toPrecision(6)));

/** A coordinate that runs straight from `from` at `$u` = 0 to `to` at 1, written tidily. */
export function linearInU(from: number, to: number): string {
    const step = to - from;
    if (step === 0) return fmt(from);
    if (from === 0) return `${fmt(step)} * $u`;
    return `${fmt(from)} ${step < 0 ? '-' : '+'} ${fmt(Math.abs(step))} * $u`;
}

/**
 * The details to draw: each shape, profile or wire path with stretches as its points,
 * which only the editor can sample. Forms keep the stored ones.
 */
export function drawn(details: ProjectDetails): ProjectDetails {
    const graded = details.graded_copies ?? [];
    if (!details.geometry.some(sampled) && !graded.some((g) => g.copies.some(sampled)))
        return details;
    return {
        ...details,
        geometry: details.geometry.map(withSamples),
        graded_copies: graded.map((g) => ({ ...g, copies: g.copies.map(withSamples) }))
    };
}
