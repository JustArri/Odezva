/**
 * Polygons with arcs, bevels and holes, and traces, as the editor's
 * `contours` builds them, turned into loops of points for drawing: arcs in
 * short chords. Every loop turns so that the nonzero rule fills the shape:
 * outlines and a trace's parts counterclockwise, holes clockwise.
 */
import type { XZ } from '$lib/transform';

export type Piece =
    | { kind: 'line'; a: XZ; b: XZ }
    | { kind: 'arc'; center: XZ; radius: number; start: number; sweep: number };

/** A polygon's or a path's point with what it may carry, as values. */
export type Corner = { at: XZ; through?: XZ; fillet?: number; chamfer?: number };

const TAU = 2 * Math.PI;
const sub = (a: XZ, b: XZ): XZ => [a[0] - b[0], a[1] - b[1]];
const len = (a: XZ) => Math.hypot(a[0], a[1]);
const onCircle = (c: XZ, r: number, t: number): XZ => [
    c[0] + r * Math.cos(t),
    c[1] + r * Math.sin(t)
];
const mod = (v: number, m: number) => ((v % m) + m) % m;

export function pieceStart(piece: Piece): XZ {
    return piece.kind === 'line' ? piece.a : onCircle(piece.center, piece.radius, piece.start);
}

export function pieceEnd(piece: Piece): XZ {
    return piece.kind === 'line'
        ? piece.b
        : onCircle(piece.center, piece.radius, piece.start + piece.sweep);
}

/** The arc from `a` through `m` to `b`, or `null` when they lie on a line. */
export function arcThrough(a: XZ, m: XZ, b: XZ): Piece | null {
    const d = 2 * (a[0] * (m[1] - b[1]) + m[0] * (b[1] - a[1]) + b[0] * (a[1] - m[1]));
    const span = Math.max(len(sub(b, a)), len(sub(m, a)));
    if (Math.abs(d) <= 1e-9 * span * span) return null;
    const [a2, m2, b2] = [a, m, b].map((p) => p[0] ** 2 + p[1] ** 2);
    const center: XZ = [
        (a2 * (m[1] - b[1]) + m2 * (b[1] - a[1]) + b2 * (a[1] - m[1])) / d,
        (a2 * (b[0] - m[0]) + m2 * (a[0] - b[0]) + b2 * (m[0] - a[0])) / d
    ];
    const angle = (p: XZ) => Math.atan2(p[1] - center[1], p[0] - center[0]);
    const [ta, tm, tb] = [angle(a), angle(m), angle(b)];
    const ccw = mod(tb - ta, TAU);
    const sweep = mod(tm - ta, TAU) < ccw ? ccw : ccw - TAU;
    return { kind: 'arc', center, radius: len(sub(a, center)), start: ta, sweep };
}

function edges(points: Corner[], closed: boolean): Piece[] {
    const n = points.length;
    const count = closed ? n : n - 1;
    const out: Piece[] = [];
    for (let k = 0; k < count; k++) {
        const next = points[(k + 1) % n];
        const [a, b] = [points[k].at, next.at];
        const arc = next.through ? arcThrough(a, next.through, b) : null;
        out.push(arc ?? { kind: 'line', a, b });
    }
    return out;
}

/** A polygon's loop of pieces: its arcs, and its corners rounded or cut. */
export function polygonLoop(points: Corner[]): Piece[] {
    const n = points.length;
    const base = edges(points, true);
    const cut = new Array<number>(n).fill(0);
    const bevels: (Piece | null)[] = new Array(n).fill(null);
    for (let k = 0; k < n; k++) {
        const { fillet, chamfer, at: p } = points[k];
        const size = fillet ?? chamfer;
        if (!size) continue;
        const [before, after] = [base[(k + n - 1) % n], base[k]];
        if (before.kind !== 'line' || after.kind !== 'line') continue;
        const uIn = sub(p, before.a).map((v) => v / len(sub(p, before.a))) as XZ;
        const uOut = sub(after.b, p).map((v) => v / len(sub(after.b, p))) as XZ;
        const theta = Math.acos(Math.max(-1, Math.min(1, -(uIn[0] * uOut[0] + uIn[1] * uOut[1]))));
        if (theta >= Math.PI - 1e-9) continue;
        const back = fillet ? size / Math.tan(theta / 2) : size;
        cut[k] = back;
        const q1: XZ = [p[0] - uIn[0] * back, p[1] - uIn[1] * back];
        const q2: XZ = [p[0] + uOut[0] * back, p[1] + uOut[1] * back];
        if (fillet) {
            const bisector = sub(uOut, uIn);
            const reach = len(bisector) || 1;
            const along = size / Math.sin(theta / 2);
            const center: XZ = [
                p[0] + (bisector[0] / reach) * along,
                p[1] + (bisector[1] / reach) * along
            ];
            const angle = (q: XZ) => Math.atan2(q[1] - center[1], q[0] - center[0]);
            const start = angle(q1);
            const sweep = mod(angle(q2) - start + Math.PI, TAU) - Math.PI;
            bevels[k] = { kind: 'arc', center, radius: size, start, sweep };
        } else bevels[k] = { kind: 'line', a: q1, b: q2 };
    }
    const out: Piece[] = [];
    for (let k = 0; k < n; k++) {
        const next = (k + 1) % n;
        const edge = base[k];
        if (edge.kind === 'line') {
            const span = len(sub(edge.b, edge.a));
            const u = sub(edge.b, edge.a).map((v) => v / span) as XZ;
            out.push({
                kind: 'line',
                a: [edge.a[0] + u[0] * cut[k], edge.a[1] + u[1] * cut[k]],
                b: [edge.b[0] - u[0] * cut[next], edge.b[1] - u[1] * cut[next]]
            });
        } else out.push(edge);
        const bevel = bevels[next];
        if (bevel) out.push(bevel);
    }
    return out;
}

/** Points along a piece, its end left out; arcs in chords of at most τ/64. */
function along(piece: Piece): XZ[] {
    if (piece.kind === 'line') return [piece.a];
    const n = Math.max(4, Math.ceil((Math.abs(piece.sweep) / TAU) * 64));
    return Array.from({ length: n }, (_, k) =>
        onCircle(piece.center, piece.radius, piece.start + (piece.sweep * k) / n)
    );
}

export const loopPoints = (pieces: Piece[]): XZ[] => pieces.flatMap(along);

export function signedArea(points: XZ[]): number {
    let sum = 0;
    for (let i = 0; i < points.length; i++) {
        const [a, b] = [points[i], points[(i + 1) % points.length]];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    return sum / 2;
}

/** The loop turned counterclockwise, or clockwise when `clockwise`. */
export function oriented(points: XZ[], clockwise = false): XZ[] {
    return signedArea(points) < 0 !== clockwise ? [...points].reverse() : points;
}

/** A polygon's loops for drawing: its outline counterclockwise, holes clockwise. */
export function polygonLoops(points: Corner[], holes: Corner[][]): XZ[][] {
    return [
        oriented(loopPoints(polygonLoop(points))),
        ...holes.map((hole) => oriented(loopPoints(polygonLoop(hole)), true))
    ];
}

function circle(center: XZ, r: number): XZ[] {
    return Array.from({ length: 48 }, (_, k) => onCircle(center, r, (TAU * k) / 48));
}

/** A path's centerline. */
export const pathLine = (points: Corner[]): Piece[] => edges(points, false);

/**
 * A trace as loops whose union, by the nonzero rule, is it: a band along
 * each piece and a disk at each bend, and at round ends.
 */
export function traceLoops(pieces: Piece[], half: number, flat: boolean): XZ[][] {
    const loops: XZ[][] = [];
    for (const piece of pieces) {
        if (piece.kind === 'line') {
            const d = sub(piece.b, piece.a);
            const n: XZ = [(-d[1] / len(d)) * half, (d[0] / len(d)) * half];
            loops.push(
                oriented([
                    [piece.a[0] + n[0], piece.a[1] + n[1]],
                    [piece.a[0] - n[0], piece.a[1] - n[1]],
                    [piece.b[0] - n[0], piece.b[1] - n[1]],
                    [piece.b[0] + n[0], piece.b[1] + n[1]]
                ])
            );
        } else {
            const outer = along({ ...piece, radius: piece.radius + half });
            outer.push(pieceEnd({ ...piece, radius: piece.radius + half }));
            const r = Math.max(piece.radius - half, 0);
            const inner = along({ ...piece, radius: r });
            inner.push(pieceEnd({ ...piece, radius: r }));
            loops.push(oriented([...outer, ...inner.reverse()]));
        }
    }
    const joints = pieces.slice(1).map(pieceStart);
    if (!flat) joints.push(pieceStart(pieces[0]), pieceEnd(pieces[pieces.length - 1]));
    for (const joint of joints) loops.push(circle(joint, half));
    return loops;
}

/** Whether loops hold a point by the nonzero rule, edges included. */
export function loopsContain(loops: XZ[][], [x, z]: XZ): boolean {
    let winding = 0;
    for (const points of loops) {
        for (let i = 0; i < points.length; i++) {
            const [a, b] = [points[i], points[(i + 1) % points.length]];
            if (a[1] <= z) {
                if (b[1] > z && (b[0] - a[0]) * (z - a[1]) - (x - a[0]) * (b[1] - a[1]) > 0)
                    winding++;
            } else if (b[1] <= z && (b[0] - a[0]) * (z - a[1]) - (x - a[0]) * (b[1] - a[1]) < 0)
                winding--;
        }
    }
    return winding !== 0;
}

/** The distance from a point to the loops' edges. */
export function loopsDistance(loops: XZ[][], q: XZ): number {
    let best = Infinity;
    for (const points of loops) {
        for (let i = 0; i < points.length; i++) {
            const [a, b] = [points[i], points[(i + 1) % points.length]];
            const d = sub(b, a);
            const dd = d[0] ** 2 + d[1] ** 2;
            const t = dd
                ? Math.max(0, Math.min(1, ((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / dd))
                : 0;
            best = Math.min(best, Math.hypot(q[0] - a[0] - t * d[0], q[1] - a[1] - t * d[1]));
        }
    }
    return best;
}

/**
 * The loops with every side moved `inward` (out when negative), each
 * corner along its miter, as a taper moves them at a height.
 */
export function insetLoops(loops: XZ[][], inward: number): XZ[][] {
    if (!inward) return loops;
    return loops.map((points) => {
        const n = points.length;
        // Each loop turns with the region on its left: out is to the right.
        const normals = points.map((a, i) => {
            const d = sub(points[(i + 1) % n], a);
            const l = len(d) || 1;
            return [d[1] / l, -d[0] / l] as XZ;
        });
        return points.map((p, i) => {
            const [u, v] = [normals[(i + n - 1) % n], normals[i]];
            const scale = Math.max(1 + u[0] * v[0] + u[1] * v[1], 0.1);
            return [
                p[0] - (inward * (u[0] + v[0])) / scale,
                p[1] - (inward * (u[1] + v[1])) / scale
            ];
        });
    });
}

/**
 * The loops' edges that bound their union: each loop has the shape on its
 * left, so an edge whose right side is inside belongs to another part.
 */
export function boundarySegments(loops: XZ[][]): [XZ, XZ][] {
    const span = Math.max(
        ...loops.flat().map((p) => Math.abs(p[0])),
        ...loops.flat().map((p) => Math.abs(p[1])),
        1
    );
    const nudge = 1e-7 * span;
    const out: [XZ, XZ][] = [];
    for (const points of loops) {
        for (let i = 0; i < points.length; i++) {
            const [a, b] = [points[i], points[(i + 1) % points.length]];
            const d = sub(b, a);
            const l = len(d);
            if (!l) continue;
            const right: XZ = [
                (a[0] + b[0]) / 2 + (d[1] / l) * nudge,
                (a[1] + b[1]) / 2 - (d[0] / l) * nudge
            ];
            if (!loopsContain(loops, right)) out.push([a, b]);
        }
    }
    return out;
}
