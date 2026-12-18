/**
 * Values along a straight line across a map on a rectilinear grid, bilinear within each
 * cell; NaN where the line leaves the grid or meets a skipped node, such as a conductor's.
 */
export function sampleAlong(
    values: ArrayLike<number>,
    x: ArrayLike<number>,
    z: ArrayLike<number>,
    from: [number, number],
    to: [number, number],
    count = 200,
    skip: ((node: number) => boolean) | null = null
): { distance: number[]; value: number[] } {
    const nz = z.length;
    const length = Math.hypot(to[0] - from[0], to[1] - from[1]);
    const distance: number[] = [];
    const value: number[] = [];
    for (let s = 0; s < count; s++) {
        const t = count > 1 ? s / (count - 1) : 0;
        const px = from[0] + t * (to[0] - from[0]);
        const pz = from[1] + t * (to[1] - from[1]);
        distance.push(t * length);
        const cx = locate(x, px);
        const cz = locate(z, pz);
        if (!cx || !cz) {
            value.push(NaN);
            continue;
        }
        let sum = 0;
        let ok = true;
        for (const [di, dk] of [
            [0, 0],
            [1, 0],
            [0, 1],
            [1, 1]
        ]) {
            const wx = di ? cx[1] : 1 - cx[1];
            const wz = dk ? cz[1] : 1 - cz[1];
            if (wx * wz === 0) continue;
            const node = (cx[0] + di) * nz + cz[0] + dk;
            if (skip?.(node)) ok = false;
            sum += wx * wz * values[node];
        }
        value.push(ok ? sum : NaN);
    }
    return { distance, value };
}

/** The cell holding `value` along an ascending axis and where in it, or null outside. */
function locate(axis: ArrayLike<number>, value: number): [number, number] | null {
    const last = axis.length - 1;
    if (last < 1 || !(value >= axis[0] && value <= axis[last])) return null;
    let low = 0;
    let high = last;
    while (high - low > 1) {
        const mid = (low + high) >> 1;
        if (axis[mid] <= value) low = mid;
        else high = mid;
    }
    return [low, (value - axis[low]) / (axis[high] - axis[low] || 1)];
}
