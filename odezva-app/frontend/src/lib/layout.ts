/**
 * The layout view's geometry: what a click snaps to, and which trace ends
 * are open or lie on their net's copper without an anchor
 * ([design](../../../../book/src/design/hf-pcb-editor.md)).
 */

import type { Anchor, BoardView } from '$lib/generated/editor/models';

export type Pt = [number, number];

/** Where a point snapped: its place, and the anchor it writes, if any. */
export type Snap = { at: Pt; anchor: Anchor | null; label: string | null };

/** A named point the pointer may snap to, on one copper layer. */
export type Target = { at: Pt; anchor: Anchor; label: string };

const near = (a: number, b: number) =>
    Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(a), Math.abs(b));

/** The drawn anchors a point may sit on: a path's ends and a via's center. */
const ENDS = ['start', 'end', 'center'];

/**
 * The anchors on copper layer `layer` (at height `z`): the board's pads and
 * its drawn copper's and vias' anchors, a pad dropped to another layer
 * (`C1.1@B.Cu`) only on that layer.
 */
export function targets(view: BoardView, board: number, z: number): Target[] {
    const found: Target[] = [];
    for (const { name, point } of view.anchors)
        if (near(point[2], z))
            found.push({
                at: [point[0], point[1]],
                anchor: { node: board, at: name },
                label: `pad ${name}`
            });
    for (const { node, name, point } of view.drawn?.features ?? [])
        if (near(point[2], z) && ENDS.includes(name.split('@')[0]))
            found.push({ at: [point[0], point[1]], anchor: { node, at: name }, label: name });
    return found;
}

/**
 * Where `p` snaps: to the nearest target within `radius`, else to the grid
 * of `step` (none when 0).
 */
export function snap(p: Pt, found: Target[], radius: number, step: number): Snap {
    let best: Target | null = null;
    let distance = radius;
    for (const target of found) {
        const d = Math.hypot(target.at[0] - p[0], target.at[1] - p[1]);
        // The first of those as near wins: a pad before a trace ending on it.
        if (d < distance || (d === distance && !best)) {
            best = target;
            distance = d;
        }
    }
    if (best) return { at: best.at, anchor: best.anchor, label: best.label };
    const round = (v: number) => (step > 0 ? Math.round(v / step) * step : v);
    return { at: [round(p[0]), round(p[1])], anchor: null, label: null };
}

/** The signed area of the loop `ring`. */
export function area(ring: number[][]): number {
    let sum = 0;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++)
        sum += (ring[j][0] - ring[i][0]) * (ring[j][1] + ring[i][1]);
    return sum / 2;
}

/** Whether `p` is inside the loop `ring` (even–odd). */
export function inside(ring: number[][], p: Pt): boolean {
    let within = false;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
        const [xi, yi] = ring[i];
        const [xj, yj] = ring[j];
        if (yi > p[1] !== yj > p[1] && p[0] < ((xj - xi) * (p[1] - yi)) / (yj - yi) + xi)
            within = !within;
    }
    return within;
}

/** How far `p` is from the loop `ring`'s edges. */
export function edgeDistance(ring: number[][], p: Pt): number {
    let best = Infinity;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
        const [ax, ay] = ring[j];
        const [bx, by] = ring[i];
        const dx = bx - ax;
        const dy = by - ay;
        const length = dx * dx + dy * dy;
        const t =
            length > 0
                ? Math.min(1, Math.max(0, ((p[0] - ax) * dx + (p[1] - ay) * dy) / length))
                : 0;
        best = Math.min(best, Math.hypot(p[0] - ax - t * dx, p[1] - ay - t * dy));
    }
    return best;
}

/** A trace end the view marks. */
export type OpenEnd = {
    node: number;
    end: 'start' | 'end';
    at: Pt;
    /** `loose`: on copper of its net, not anchored to it; `open`: on no copper. */
    kind: 'loose' | 'open';
};

/**
 * The ends of the board's paths that touch nothing, or that lie on copper of
 * their net without an anchor; ends `anchored` names, and ends on the
 * board's edge (where a port goes), are left alone.
 */
export function openEnds(
    view: BoardView,
    anchored: (node: number, end: 'start' | 'end') => boolean
): OpenEnd[] {
    const found: OpenEnd[] = [];
    for (const path of view.drawn?.paths ?? []) {
        if (path.points.length < 2) continue;
        for (const end of ['start', 'end'] as const) {
            if (anchored(path.node, end)) continue;
            const q = path.points[end === 'start' ? 0 : path.points.length - 1];
            const at: Pt = [q[0], q[1]];
            if (view.outline.some((ring) => edgeDistance(ring, at) <= path.width / 2 + 1e-9))
                continue;
            const others = view.copper.filter(
                (piece) =>
                    piece.layer === path.layer &&
                    piece.node !== path.node &&
                    inside(piece.outline, at)
            );
            if (others.some((piece) => piece.net === path.net))
                found.push({ node: path.node, end, at, kind: 'loose' });
            else if (!others.length) found.push({ node: path.node, end, at, kind: 'open' });
        }
    }
    return found;
}

/** A number as an expression: short, without float noise. */
export const literal = (v: number) => String(Number(v.toPrecision(10)));

/** Whether an expression is a plain number, which dragging may change. */
export const isNumber = (expression: string | undefined) =>
    expression != null && /^\s*-?(\d+\.?\d*|\.\d+)(e-?\d+)?\s*$/i.test(expression);

/** The nearest point on polyline `line` to `p`, and how far it is. */
export function lineDistance(line: number[][], p: Pt): number {
    let best = Infinity;
    for (let k = 1; k < line.length; k++)
        best = Math.min(best, edgeDistance([line[k - 1], line[k]], p));
    return best;
}
