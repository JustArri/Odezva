/**
 * Where voltage paths and current loops lie, as the FDTDs take them: a path's ends on mesh
 * nodes, running along x, then y, then z; a loop's sides on cell centers.
 */

export type Vec3 = [number, number, number];

/** A mesh's lines along each axis, PML included, and its extent; `null` for an axis the
 * mesh does not have (y in 2D). Without a mesh, points stay where they are written. */
export type MeshLines = {
    lines: [number[] | null, number[] | null, number[] | null];
    extent: [[number, number] | null, [number, number] | null, [number, number] | null];
};

function nearest(values: number[], value: number): number {
    let best = values[0];
    for (const candidate of values)
        if (Math.abs(candidate - value) < Math.abs(best - value)) best = candidate;
    return best;
}

/** The extent's node nearest `value` along `axis`, or `value` itself. */
function node(mesh: MeshLines | null, axis: number, value: number): number {
    const lines = mesh?.lines[axis];
    const extent = mesh?.extent[axis];
    if (!lines || !extent) return value;
    const inside = lines.filter((at) => at >= extent[0] - 1e-9 && at <= extent[1] + 1e-9);
    return inside.length ? nearest(inside, value) : value;
}

/** The center of the extent's cell nearest `value` along `axis`, or `value` itself. */
function center(mesh: MeshLines | null, axis: number, value: number): number {
    const lines = mesh?.lines[axis];
    const extent = mesh?.extent[axis];
    if (!lines || !extent) return value;
    const centers: number[] = [];
    for (let i = 0; i + 1 < lines.length; i++)
        if (lines[i] >= extent[0] - 1e-9 && lines[i + 1] <= extent[1] + 1e-9)
            centers.push((lines[i] + lines[i + 1]) / 2);
    return centers.length ? nearest(centers, value) : value;
}

/** A voltage path's corners, from `position` to `end`, along x, then y, then z, each
 * leg left out where it has no length. */
export function voltagePath(position: Vec3, end: Vec3, mesh: MeshLines | null): Vec3[] {
    const from = position.map((value, axis) => node(mesh, axis, value)) as Vec3;
    const to = end.map((value, axis) => node(mesh, axis, value)) as Vec3;
    const corners: Vec3[] = [from];
    const at = [...from] as Vec3;
    for (let axis = 0; axis < 3; axis++) {
        if (at[axis] === to[axis]) continue;
        at[axis] = to[axis];
        corners.push([...at] as Vec3);
    }
    return corners;
}

/**
 * A current loop's four corners in the order it runs: counterclockwise seen from the
 * positive side of the axis it is flat in, its sides on cell centers. Also that axis.
 * `along` gives the axis and keeps the plane where `min` has it (y in 2D, a port's
 * normal); without it the loop is flat along its thinnest axis, on cell centers.
 */
export function currentLoop(
    min: Vec3,
    max: Vec3,
    along: number | null,
    mesh: MeshLines | null
): { corners: Vec3[]; flat: number } {
    let flat = along ?? 1;
    if (along == null)
        for (const axis of [0, 2]) if (max[axis] - min[axis] < max[flat] - min[flat]) flat = axis;
    const [b, c] = [(flat + 1) % 3, (flat + 2) % 3];
    const plane = along != null ? min[flat] : center(mesh, flat, (min[flat] + max[flat]) / 2);
    const [b0, b1] = [center(mesh, b, min[b]), center(mesh, b, max[b])];
    const [c0, c1] = [center(mesh, c, min[c]), center(mesh, c, max[c])];
    const corner = (bv: number, cv: number): Vec3 => {
        const point: Vec3 = [0, 0, 0];
        point[flat] = plane;
        point[b] = bv;
        point[c] = cv;
        return point;
    };
    // Along b at c's low side, along c at b's high side, then back.
    return { corners: [corner(b0, c0), corner(b1, c0), corner(b1, c1), corner(b0, c1)], flat };
}
