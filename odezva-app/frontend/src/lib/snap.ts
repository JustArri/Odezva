import type { Outline } from '$lib/shapes';
import type { XZ } from '$lib/transform';

/**
 * What a shape snaps by: its points (corners, edge middles, centers and
 * axis ends) and its edges as segments, curves as short chords.
 */
export type Features = { points: XZ[]; edges: [XZ, XZ][] };

/** Chords per full turn of a curve. */
const CHORDS = 96;

const TAU = 2 * Math.PI;

function closed(points: XZ[]): [XZ, XZ][] {
    return points.map((p, i) => [p, points[(i + 1) % points.length]]);
}

function open(points: XZ[]): [XZ, XZ][] {
    return points.slice(1).map((p, i) => [points[i], p]);
}

const mid = (a: XZ, b: XZ): XZ => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];

/** The snap features of an outline where it is. */
export function features(shape: Outline): Features {
    if (shape.kind === 'polygon') {
        const edges = closed(shape.points);
        return { points: [...shape.points, ...edges.map(([a, b]) => mid(a, b))], edges };
    }
    const { center, axes } = shape;
    const at = (radius: number, angle: number): XZ => {
        const [c, s] = [radius * Math.cos(angle), radius * Math.sin(angle)];
        return [
            center[0] + axes[0][0] * c + axes[0][1] * s,
            center[1] + axes[1][0] * c + axes[1][1] * s
        ];
    };
    const arc = (radius: number, start: number, sweep: number) => {
        const count = Math.max(2, Math.ceil((CHORDS * sweep) / TAU));
        return Array.from({ length: count + 1 }, (_, i) => at(radius, start + (sweep * i) / count));
    };
    const quarters = (radius: number) => [0, 1, 2, 3].map((k) => at(radius, (k * Math.PI) / 2));
    if (shape.kind === 'ellipse') {
        return { points: [center, ...quarters(1)], edges: closed(arc(1, 0, TAU).slice(0, -1)) };
    }
    const { inner, outer, sector } = shape;
    if (!sector) {
        const points = [center, ...quarters(outer), ...(inner > 0 ? quarters(inner) : [])];
        const edges = closed(arc(outer, 0, TAU).slice(0, -1));
        if (inner > 0) edges.push(...closed(arc(inner, 0, TAU).slice(0, -1)));
        return { points, edges };
    }
    const { start, sweep } = sector;
    const end = start + sweep;
    const outerArc = arc(outer, start, sweep);
    const points = [at(outer, start), at(outer, end), at(outer, start + sweep / 2), center];
    const edges = open(outerArc);
    if (inner > 0) {
        points.push(at(inner, start), at(inner, end), at(inner, start + sweep / 2));
        edges.push(...open(arc(inner, start, sweep)));
        edges.push([at(inner, start), at(outer, start)], [at(inner, end), at(outer, end)]);
    } else {
        edges.push([center, at(outer, start)], [center, at(outer, end)]);
    }
    return { points, edges };
}

/** Features moved by `shift`. */
export function shifted(of: Features, [dx, dz]: XZ): Features {
    const move = ([x, z]: XZ): XZ => [x + dx, z + dz];
    return {
        points: of.points.map(move),
        edges: of.edges.map(([a, b]) => [move(a), move(b)])
    };
}

/** The point of segment a–b nearest to p. */
export function nearestOn([a, b]: [XZ, XZ], p: XZ): XZ {
    const [ux, uz] = [b[0] - a[0], b[1] - a[1]];
    const length = ux * ux + uz * uz;
    const t = length > 0 ? ((p[0] - a[0]) * ux + (p[1] - a[1]) * uz) / length : 0;
    const k = Math.min(1, Math.max(0, t));
    return [a[0] + k * ux, a[1] + k * uz];
}

/**
 * A snap: the shift that makes it, where it touches (to mark it), and for
 * an edge its direction, along which the snapped thing may still slide.
 */
export type Snap = { shift: XZ; at: XZ; kind: 'point' | 'edge'; along?: XZ };

function direction([a, b]: [XZ, XZ]): XZ {
    const length = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
    return [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
}

/**
 * The smallest shift within `tolerance` that puts a moving point on a
 * still point, or else a point of either on an edge of the other. Points
 * win over edges, so corners meet exactly where an edge passes near.
 */
export function snapMove(moving: Features[], still: Features[], tolerance: number): Snap | null {
    // Set in `consider`, which control flow analysis does not follow.
    let best = null as Snap | null;
    let distance = tolerance;
    const consider = (from: XZ, to: XZ, edge?: [XZ, XZ]) => {
        const d = Math.hypot(to[0] - from[0], to[1] - from[1]);
        if (d <= distance) {
            distance = d;
            const shift: XZ = [to[0] - from[0], to[1] - from[1]];
            best = edge
                ? { shift, at: to, kind: 'edge', along: direction(edge) }
                : { shift, at: to, kind: 'point' };
        }
    };
    const near = (p: XZ, [a, b]: [XZ, XZ]) =>
        Math.min(a[0], b[0]) - distance <= p[0] &&
        p[0] <= Math.max(a[0], b[0]) + distance &&
        Math.min(a[1], b[1]) - distance <= p[1] &&
        p[1] <= Math.max(a[1], b[1]) + distance;

    for (const m of moving)
        for (const p of m.points) for (const s of still) for (const q of s.points) consider(p, q);
    if (best) return best;

    for (const m of moving)
        for (const s of still) {
            for (const p of m.points)
                for (const edge of s.edges)
                    if (near(p, edge)) consider(p, nearestOn(edge, p), edge);
            // A still corner on a moving edge: the edge's point moves onto it.
            for (const q of s.points)
                for (const edge of m.edges)
                    if (near(q, edge)) consider(nearestOn(edge, q), q, edge);
        }
    return best;
}
