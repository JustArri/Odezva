/**
 * A tube's line in 3D, as the editor builds it: straight edges, arcs
 * through a point, and corners rounded by fillets, the bend radii. The
 * views draw, bound and slice tubes from it.
 */

import type { Vec3 } from '$lib/solids';

export type Piece3 =
    | { kind: 'segment'; a: Vec3; b: Vec3 }
    /** `center + radius·(cos t·u + sin t·v)` for t from 0 to `sweep`. */
    | { kind: 'arc'; center: Vec3; u: Vec3; v: Vec3; radius: number; sweep: number };

export type TubeLine = { pieces: Piece3[]; closed: boolean };

/** A point of a tube's line: where it is, the arc into it, its fillet. */
export type LinePoint = { at: Vec3; through?: Vec3; fillet?: number };

const TAU = 2 * Math.PI;
export const sub = (a: Vec3, b: Vec3): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
export const add = (a: Vec3, b: Vec3): Vec3 => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
export const scale = (a: Vec3, s: number): Vec3 => [a[0] * s, a[1] * s, a[2] * s];
export const dot = (a: Vec3, b: Vec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
export const cross = (a: Vec3, b: Vec3): Vec3 => [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0]
];
export const norm = (a: Vec3) => Math.sqrt(dot(a, a));
export const unit = (a: Vec3): Vec3 | null => {
    const n = norm(a);
    return n > 0 ? scale(a, 1 / n) : null;
};

export function pieceAt(piece: Piece3, s: number): Vec3 {
    if (piece.kind === 'segment') return add(piece.a, scale(sub(piece.b, piece.a), s));
    const t = s * piece.sweep;
    return add(
        piece.center,
        scale(add(scale(piece.u, Math.cos(t)), scale(piece.v, Math.sin(t))), piece.radius)
    );
}

export function pieceTangent(piece: Piece3, s: number): Vec3 {
    if (piece.kind === 'segment') return unit(sub(piece.b, piece.a)) ?? [0, 0, 1];
    const t = s * piece.sweep;
    return add(scale(piece.u, -Math.sin(t)), scale(piece.v, Math.cos(t)));
}

export const pieceLength = (piece: Piece3) =>
    piece.kind === 'segment' ? norm(sub(piece.b, piece.a)) : piece.radius * piece.sweep;

/** The fraction along a piece of its point nearest `p`: exactly 0 or 1 at its ends. */
export function pieceNearest(piece: Piece3, p: Vec3): number {
    if (piece.kind === 'segment') {
        const d = sub(piece.b, piece.a);
        const dd = dot(d, d);
        return dd === 0 ? 0 : Math.min(1, Math.max(0, dot(sub(p, piece.a), d) / dd));
    }
    const q = sub(p, piece.center);
    const [x, y] = [dot(q, piece.u), dot(q, piece.v)];
    if (x === 0 && y === 0) return 0;
    const theta = (Math.atan2(y, x) + TAU) % TAU;
    if (theta <= piece.sweep) return theta / piece.sweep;
    return norm(sub(p, pieceAt(piece, 0))) <= norm(sub(p, pieceAt(piece, 1))) ? 0 : 1;
}

function arcThrough(a: Vec3, m: Vec3, b: Vec3): Piece3 | null {
    const [e1, e2] = [sub(m, a), sub(b, a)];
    const n = cross(e1, e2);
    const nn = dot(n, n);
    const span = Math.max(norm(e1), norm(e2));
    if (Math.sqrt(nn) <= 1e-9 * span * span) return null;
    const offset = scale(
        add(scale(cross(e2, n), dot(e1, e1)), scale(cross(n, e1), dot(e2, e2))),
        1 / (2 * nn)
    );
    const center = add(a, offset);
    const u = unit(sub(a, center));
    const axis = unit(n);
    if (!u || !axis) return null;
    const v = cross(axis, u);
    const q = sub(b, center);
    const sweep = (Math.atan2(dot(q, v), dot(q, u)) + TAU) % TAU;
    return { kind: 'arc', center, u, v, radius: norm(sub(a, center)), sweep };
}

/**
 * The line through `points`, or `null` where the editor would refuse it:
 * an arc through a point on its chord, a fillet that doesn't fit.
 */
export function tubeLine(points: LinePoint[]): TubeLine | null {
    const n = points.length;
    if (n < 2) return null;
    const size = Math.max(1e-300, ...points.flatMap((p) => p.at.map(Math.abs)));
    const same = (a: Vec3, b: Vec3) => norm(sub(a, b)) <= 1e-12 * size;
    const closed = n >= 3 && same(points[0].at, points[n - 1].at);
    const edges: { piece: Piece3; trim: [number, number] }[] = [];
    for (let k = 1; k < n; k++) {
        const [a, b] = [points[k - 1].at, points[k].at];
        const through = points[k].through;
        const piece: Piece3 | null = through
            ? arcThrough(a, through, b)
            : same(a, b)
              ? null
              : { kind: 'segment', a, b };
        if (!piece) return null;
        edges.push({ piece, trim: [0, 0] });
    }
    const arcs = new Map<number, Piece3>();
    for (let k = 0; k < n; k++) {
        const fillet = points[k].fillet;
        if (!fillet) continue;
        const pair =
            k === 0 && closed ? [edges.length - 1, 0] : k > 0 && k < n - 1 ? [k - 1, k] : null;
        if (!pair) return null;
        const [before, after] = [edges[pair[0]].piece, edges[pair[1]].piece];
        if (before.kind !== 'segment' || after.kind !== 'segment') return null;
        const corner = before.b;
        const [d1, d2] = [unit(sub(corner, before.a)), unit(sub(after.b, corner))];
        if (!d1 || !d2) continue;
        const turn = Math.acos(Math.min(1, Math.max(-1, dot(d1, d2))));
        if (turn <= 1e-9) continue;
        if (turn >= Math.PI - 1e-9) return null;
        const reach = fillet * Math.tan(turn / 2);
        edges[pair[0]].trim[1] = reach;
        edges[pair[1]].trim[0] = reach;
        const inward = unit(sub(d2, d1));
        if (!inward) continue;
        const center = add(corner, scale(inward, fillet / Math.cos(turn / 2)));
        const from = sub(corner, scale(d1, reach));
        const to = add(corner, scale(d2, reach));
        const u = unit(sub(from, center));
        const q = sub(to, center);
        const v = u && unit(sub(q, scale(u, dot(q, u))));
        if (!u || !v) continue;
        arcs.set(k, { kind: 'arc', center, u, v, radius: fillet, sweep: turn });
    }
    const pieces: Piece3[] = [];
    edges.forEach((edge, e) => {
        const piece = edge.piece;
        if (piece.kind === 'segment') {
            const length = norm(sub(piece.b, piece.a));
            if (edge.trim[0] + edge.trim[1] > length * (1 + 1e-9)) {
                pieces.length = 0;
                return;
            }
            const d = scale(sub(piece.b, piece.a), 1 / length);
            const [a, b] = [
                add(piece.a, scale(d, edge.trim[0])),
                sub(piece.b, scale(d, edge.trim[1]))
            ];
            if (norm(sub(b, a)) > 1e-12 * size) pieces.push({ kind: 'segment', a, b });
        } else pieces.push(piece);
        const corner = closed && e + 1 === n - 1 ? 0 : e + 1;
        const arc = arcs.get(corner);
        if (arc) pieces.push(arc);
    });
    return pieces.length ? { pieces, closed } : null;
}

/** The nearest point's piece, fraction along it, and distance. */
export function lineNearest(line: TubeLine, p: Vec3): [number, number, number] {
    let best: [number, number, number] = [0, 0, Infinity];
    line.pieces.forEach((piece, k) => {
        const s = pieceNearest(piece, p);
        const d = norm(sub(p, pieceAt(piece, s)));
        if (d < best[2]) best = [k, s, d];
    });
    return best;
}

/** The first point and the direction out there, back along the line; the last and on along it. */
export function lineEnds(line: TubeLine): [[Vec3, Vec3], [Vec3, Vec3]] {
    const [first, last] = [line.pieces[0], line.pieces[line.pieces.length - 1]];
    return [
        [pieceAt(first, 0), scale(pieceTangent(first, 0), -1)],
        [pieceAt(last, 1), pieceTangent(last, 1)]
    ];
}

/** The point halfway along the line by length, and the direction there. */
export function lineMiddle(line: TubeLine): [Vec3, Vec3] {
    let left = line.pieces.reduce((sum, piece) => sum + pieceLength(piece), 0) / 2;
    for (const piece of line.pieces) {
        const length = pieceLength(piece);
        if (left <= length && length > 0)
            return [pieceAt(piece, left / length), pieceTangent(piece, left / length)];
        left -= length;
    }
    const last = line.pieces[line.pieces.length - 1];
    return [pieceAt(last, 1), pieceTangent(last, 1)];
}

/** The line's least and greatest points along each axis. */
export function lineBounds(line: TubeLine): { min: Vec3; max: Vec3 } {
    const min: Vec3 = [Infinity, Infinity, Infinity];
    const max: Vec3 = [-Infinity, -Infinity, -Infinity];
    const take = (p: Vec3) =>
        p.forEach((v, i) => {
            min[i] = Math.min(min[i], v);
            max[i] = Math.max(max[i], v);
        });
    for (const piece of line.pieces) {
        take(pieceAt(piece, 0));
        take(pieceAt(piece, 1));
        if (piece.kind !== 'arc') continue;
        for (let i = 0; i < 3; i++) {
            const peak = Math.atan2(piece.v[i], piece.u[i]);
            const reach = piece.radius * Math.hypot(piece.u[i], piece.v[i]);
            for (const [t, value] of [
                [peak, piece.center[i] + reach],
                [peak + Math.PI, piece.center[i] - reach]
            ]) {
                if (((t % TAU) + TAU) % TAU <= piece.sweep) {
                    min[i] = Math.min(min[i], value);
                    max[i] = Math.max(max[i], value);
                }
            }
        }
    }
    return { min, max };
}

/** Whether a tube of `radius` along `line`, its ends cut flat when `flat`, holds `p`. */
export function tubeContains(line: TubeLine, radius: number, flat: boolean, p: Vec3): boolean {
    const last = line.pieces.length - 1;
    const [[start, startOut], [end, endOut]] = lineEnds(line);
    return line.pieces.some((piece, k) => {
        const s = pieceNearest(piece, p);
        if (flat && !line.closed) {
            if (k === 0 && s === 0 && dot(sub(p, start), startOut) > 0) return false;
            if (k === last && s === 1 && dot(sub(p, end), endOut) > 0) return false;
        }
        return norm(sub(p, pieceAt(piece, s))) <= radius * (1 + 1e-12);
    });
}

/**
 * Rings of the tube's surface in order along its line: each a center, the
 * direction along, and a radius; a sharp corner turns the ring about the
 * corner, a round end closes in rings that shrink to a point.
 */
export function tubeStations(
    line: TubeLine,
    radius: number,
    flat: boolean
): { center: Vec3; along: Vec3; radius: number }[] {
    const stations: { center: Vec3; along: Vec3; radius: number }[] = [];
    const bend = (at: Vec3, from: Vec3, to: Vec3) => {
        const turn = Math.acos(Math.min(1, Math.max(-1, dot(from, to))));
        if (turn <= 1e-6) return;
        const steps = Math.ceil(turn / (Math.PI / 16));
        const axis = unit(cross(from, to)) ?? [0, 0, 1];
        for (let j = 1; j < steps; j++) {
            const a = (turn * j) / steps;
            // Rodrigues: `from` turned by a about the axis.
            const along = add(
                add(scale(from, Math.cos(a)), scale(cross(axis, from), Math.sin(a))),
                scale(axis, dot(axis, from) * (1 - Math.cos(a)))
            );
            stations.push({ center: at, along, radius });
        }
    };
    const [[start, startOut], [end, endOut]] = lineEnds(line);
    const cap = (at: Vec3, out: Vec3, inward: boolean) => {
        const steps = 8;
        for (let j = 0; j < steps; j++) {
            const phi = ((Math.PI / 2) * (inward ? steps - j : j + 1)) / steps;
            stations.push({
                center: add(at, scale(out, radius * Math.sin(phi))),
                along: inward ? scale(out, -1) : out,
                radius: radius * Math.cos(phi)
            });
        }
    };
    if (!flat && !line.closed) cap(start, startOut, true);
    line.pieces.forEach((piece, k) => {
        const count =
            piece.kind === 'arc' ? Math.max(2, Math.ceil(piece.sweep / (Math.PI / 32))) : 1;
        for (let j = 0; j <= count; j++) {
            if (j === 0 && k > 0) continue;
            const s = j / count;
            stations.push({ center: pieceAt(piece, s), along: pieceTangent(piece, s), radius });
        }
        const next = line.pieces[k + 1] ?? (line.closed ? line.pieces[0] : null);
        if (next) bend(pieceAt(piece, 1), pieceTangent(piece, 1), pieceTangent(next, 0));
    });
    if (!flat && !line.closed) cap(end, endOut, false);
    return stations;
}
