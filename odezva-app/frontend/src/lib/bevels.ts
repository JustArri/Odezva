/**
 * Box edge bevels as the editor reads them: which edges a bevel names, and
 * how far a point lies outside the beveled box. Edges are numbered
 * `4·c + 2·sa + sb`: the edge along axis c between the faces of the next
 * two axes, a = c + 1 and b = c + 2 (mod 3), on their min (0) or max (1)
 * sides. 2D boxes have the four edges along y, the rectangle's corners.
 */
import type { BevelString } from '$lib/generated/editor/models';

export type Vec3 = [number, number, number];

/** A fillet of radius `size`, or a chamfer `size` from the edge. */
export type EdgeBevel = { fillet: boolean; size: number };

const AXES = ['x', 'y', 'z'];

export const boxEdge = (c: number, sa: number, sb: number) => 4 * c + 2 * sa + sb;

/** Edge `e`'s name, as `x_max·z_max`. */
export function boxEdgeName(e: number): string {
    const c = Math.floor(e / 4);
    const faces: [number, number][] = [
        [(c + 1) % 3, Math.floor(e / 2) % 2],
        [(c + 2) % 3, e % 2]
    ];
    faces.sort((p, q) => p[0] - q[0]);
    return faces.map(([axis, side]) => `${AXES[axis]}_${side ? 'max' : 'min'}`).join('·');
}

function face(name: string): [number, number] | null {
    const match = /^([xyz])_(min|max)$/.exec(name.trim());
    return match ? [AXES.indexOf(match[1]), match[2] === 'max' ? 1 : 0] : null;
}

/** The edges `names` name, in 3D or 2D; `null` when one names none. */
export function bevelEdges(names: string[], three: boolean): number[] | null {
    const all = three
        ? Array.from({ length: 12 }, (_, e) => e)
        : [0, 1, 2, 3].map((k) => boxEdge(1, Math.floor(k / 2), k % 2));
    const out: number[] = [];
    for (const name of names) {
        const parts = name.split('·');
        let found: number[];
        if (parts.length === 1 && parts[0].trim() === 'all') found = all;
        else if (parts.length === 1) {
            const f = face(parts[0]);
            if (!f) return null;
            found = all.filter((e) => {
                const c = Math.floor(e / 4);
                const [a, b] = [(c + 1) % 3, (c + 2) % 3];
                return (
                    (a === f[0] && Math.floor(e / 2) % 2 === f[1]) || (b === f[0] && e % 2 === f[1])
                );
            });
        } else if (parts.length === 2) {
            const [f1, f2] = [face(parts[0]), face(parts[1])];
            if (!f1 || !f2 || f1[0] === f2[0]) return null;
            const c = 3 - f1[0] - f2[0];
            const side = (axis: number) => (f1[0] === axis ? f1[1] : f2[1]);
            const e = boxEdge(c, side((c + 1) % 3), side((c + 2) % 3));
            if (!all.includes(e)) return null;
            found = [e];
        } else return null;
        if (!found.length) return null;
        out.push(...found);
    }
    return out;
}

/** Each edge's bevel, later bevels replacing earlier; `null` while one has no value. */
export function edgeBevels(
    bevels: { edges: string[]; fillet: number | null; chamfer: number | null }[],
    three: boolean
): (EdgeBevel | null)[] | null {
    const out: (EdgeBevel | null)[] = new Array(12).fill(null);
    for (const bevel of bevels) {
        const edges = bevelEdges(bevel.edges, three);
        const size = bevel.fillet ?? bevel.chamfer;
        if (!edges || size == null) return null;
        for (const e of edges) out[e] = { fillet: bevel.fillet != null, size };
    }
    return out;
}

/**
 * How far `p` lies outside the beveled box (negative inside) and the
 * outward normal there: the most violated of its faces, its bevels' round
 * or flat cuts, and the balls of corners where three equal fillets meet.
 */
export function bevelField(
    min: Vec3,
    max: Vec3,
    bevels: (EdgeBevel | null)[],
    p: Vec3
): [number, Vec3] {
    const depth = (axis: number, side: number) =>
        side ? max[axis] - p[axis] : p[axis] - min[axis];
    const sign = (side: number) => (side ? 1 : -1);
    let best: [number, Vec3] = [-Infinity, [0, 0, 0]];
    const consider = (value: number, normal: Vec3) => {
        if (value > best[0]) best = [value, normal];
    };
    for (let axis = 0; axis < 3; axis++) {
        for (const side of [0, 1]) {
            const normal: Vec3 = [0, 0, 0];
            normal[axis] = sign(side);
            consider(-depth(axis, side), normal);
        }
    }
    for (let c = 0; c < 3; c++) {
        const [a, b] = [(c + 1) % 3, (c + 2) % 3];
        for (const sa of [0, 1]) {
            for (const sb of [0, 1]) {
                const bevel = bevels[boxEdge(c, sa, sb)];
                if (!bevel) continue;
                const [da, db, s] = [depth(a, sa), depth(b, sb), bevel.size];
                if (da >= s || db >= s) continue;
                const normal: Vec3 = [0, 0, 0];
                if (bevel.fillet) {
                    const [ea, eb] = [s - da, s - db];
                    const reach = Math.hypot(ea, eb);
                    if (reach > 0) {
                        normal[a] = (sign(sa) * ea) / reach;
                        normal[b] = (sign(sb) * eb) / reach;
                    }
                    consider(reach - s, normal);
                } else {
                    normal[a] = sign(sa) * Math.SQRT1_2;
                    normal[b] = sign(sb) * Math.SQRT1_2;
                    consider((s - da - db) * Math.SQRT1_2, normal);
                }
            }
        }
    }
    for (let corner = 0; corner < 8; corner++) {
        const sides = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
        const edges = [0, 1, 2].map(
            (c) => bevels[boxEdge(c, sides[(c + 1) % 3], sides[(c + 2) % 3])]
        );
        const r = edges[0]?.size;
        if (
            r == null ||
            !edges.every((edge) => edge?.fillet && Math.abs(edge.size - r) <= 1e-12 * r)
        )
            continue;
        const e = [0, 1, 2].map((axis) => r - depth(axis, sides[axis]));
        if (e.some((v) => v <= 0)) continue;
        const reach = Math.hypot(e[0], e[1], e[2]);
        consider(reach - r, [0, 1, 2].map((axis) => (sign(sides[axis]) * e[axis]) / reach) as Vec3);
    }
    return best;
}

/** A bevel as a request gives it, from the edges' text. */
export const bevelSource = (
    edges: string,
    kind: 'fillet' | 'chamfer',
    size: string
): BevelString => ({
    edges: edges
        .split(',')
        .map((edge) => edge.trim())
        .filter(Boolean),
    [kind]: size
});
