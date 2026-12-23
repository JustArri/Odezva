import type { MaskInfo, OptimizationInfo } from '$lib/generated/editor/models';

/** The numbers an optimization varies: its parameters and its masks' free cells. */
export function dimension(target: OptimizationInfo, masks: MaskInfo[]): number {
    return (
        (target.parameters ?? []).length +
        (target.masks ?? []).reduce(
            (sum, varied) => sum + (masks.find((mask) => mask.name === varied.mask)?.free ?? 0),
            0
        )
    );
}

/** The points the search's first batch asks for, as the job service counts them. */
export function firstBatch(target: OptimizationInfo, masks: MaskInfo[]): number {
    const n = dimension(target, masks);
    const cma = 4 + Math.floor(3 * Math.log(Math.max(n, 1)));
    if (target.algorithm === 'nelder_mead') return n + 1;
    if (target.algorithm === 'genetic') return Math.max(4, target.batch ?? 2 * cma);
    return Math.max(2, target.batch ?? cma);
}
