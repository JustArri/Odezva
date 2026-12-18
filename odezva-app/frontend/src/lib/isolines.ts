/**
 * Isolines of values on a rectilinear grid by marching squares, each crossing placed
 * linearly along a cell edge. Ambiguous cells, two corners above on a diagonal, join as
 * the cell's mean says.
 */

/** `count` levels evenly inside `range`, its ends left out: a diverging range's middle,
 * zero, is one when `count` is odd. */
export function isolineLevels(range: [number, number], count: number): number[] {
    const [low, high] = range;
    if (!(high > low) || count < 1) return [];
    return Array.from({ length: count }, (_, i) => low + ((high - low) * (i + 1)) / (count + 1));
}

/**
 * Segments where `values` cross each level: x0, z0, x1, z1 for each, in the grid's
 * coordinates. `values` are `[nx, nz]`, x outer. A cell with a skipped or non-finite
 * corner draws none.
 */
export function isolines(
    values: ArrayLike<number>,
    x: ArrayLike<number>,
    z: ArrayLike<number>,
    levels: readonly number[],
    skip: ((node: number) => boolean) | null = null
): Float32Array {
    const nx = x.length;
    const nz = z.length;
    const out: number[] = [];
    for (let i = 0; i + 1 < nx; i++) {
        for (let k = 0; k + 1 < nz; k++) {
            // Corners counterclockwise from (i, k).
            const nodes = [i * nz + k, (i + 1) * nz + k, (i + 1) * nz + k + 1, i * nz + k + 1];
            if (skip && nodes.some(skip)) continue;
            const v = nodes.map((node) => values[node]);
            if (!v.every(Number.isFinite)) continue;
            const px = [x[i], x[i + 1], x[i + 1], x[i]];
            const pz = [z[k], z[k], z[k + 1], z[k + 1]];
            const low = Math.min(...v);
            const high = Math.max(...v);
            for (const level of levels) {
                if (level < low || level > high || low === high) continue;
                const above = v.map((value) => value > level);
                // Where the level crosses edge e, from corner e to e + 1.
                const crossings: number[] = [];
                for (let e = 0; e < 4; e++) {
                    const f = (e + 1) % 4;
                    if (above[e] === above[f]) continue;
                    const t = (level - v[e]) / (v[f] - v[e]);
                    crossings.push(e, px[e] + t * (px[f] - px[e]), pz[e] + t * (pz[f] - pz[e]));
                }
                if (crossings.length === 6) {
                    out.push(crossings[1], crossings[2], crossings[4], crossings[5]);
                } else if (crossings.length === 12) {
                    // A saddle, crossings on all four edges: the lines cut off the two corners
                    // on the side the cell's mean is not, each between its two edges.
                    const mean = (v[0] + v[1] + v[2] + v[3]) / 4;
                    const at = (n: number) => [crossings[3 * n + 1], crossings[3 * n + 2]];
                    // Corner 1 lies between edges 0 and 1, corner 0 between edges 3 and 0.
                    const pairs =
                        above[0] === mean > level
                            ? [
                                  [0, 1],
                                  [2, 3]
                              ]
                            : [
                                  [3, 0],
                                  [1, 2]
                              ];
                    for (const [a, b] of pairs) out.push(...at(a), ...at(b));
                }
            }
        }
    }
    return Float32Array.from(out);
}
