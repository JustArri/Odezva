import type {
    ExprInfo,
    ExpressionValue,
    ProjectDetails,
    ShapeExprInfo,
    ShapeString
} from '$lib/generated/editor/models';
import { groupEnabled, isIdentity, objectWorld } from '$lib/transform';
import { bodyCopies, drawnBodies, leafWorld, treeOrder } from '$lib/tree';
import { planeMap } from '$lib/copies';
import { objectOf } from '$lib/nodes';

/**
 * A field's value where it is drawn; `null` without one. A value that
 * varies only by copy (`$i`, `$j`, `$k`, `$n`) is copy 0's, as the contents
 * of a copy node are copy 0; graded copies swap in their own fields.
 */
export function constant(value: ExpressionValue): number | null {
    if (value.kind === 'value') return value.value;
    if (value.kind !== 'varying') return null;
    const { time, x, y, z } = value.variables;
    return time || x || y || z ? null : value.preview;
}

/** A 1D shape's ends along z. 1D shapes are boxes, which always give z. */
export function zRange(shape: ShapeExprInfo): { start: ExprInfo; end: ExprInfo } {
    if (shape.type !== 'box') throw new Error('1D shapes are boxes');
    return { start: shape.min.z!, end: shape.max.z! };
}

/** The 1D box from `start` to `end` along z. */
export function interval(start: string, end: string): ShapeString {
    return { type: 'box', min: { z: start }, max: { z: end } };
}

/** `moved`: its transform or a group's places it elsewhere than its shape says. */
export type Span = { id: number; start: number; end: number; moved: boolean };

/**
 * Enabled objects with constant, ordered bounds where their transforms put
 * them, in project length units, in the list's order: the last in front.
 */
export function objectSpans(details: ProjectDetails): Span[] {
    return treeOrder(details).flatMap((object) => {
        if (!object.enabled || object.shape.type !== 'box') return [];
        if (!groupEnabled(details, object.parent)) return [];
        const range = zRange(object.shape);
        const start = constant(range.start.value);
        const end = constant(range.end.value);
        const map = objectWorld(details, object);
        if (start == null || end == null || !(start < end) || !map) return [];
        const along = (z: number) => map.m[1][1] * z + map.o[1];
        const [a, b] = [along(start), along(end)];
        return [
            { id: object.id, start: Math.min(a, b), end: Math.max(a, b), moved: !isIdentity(map) }
        ];
    });
}

/**
 * The other copies of objects in copy nodes, as spans: drawn, but not
 * moved by their ends, as their object is.
 */
export function copySpans(details: ProjectDetails): Span[] {
    return drawnBodies(details).flatMap(({ body }) =>
        bodyCopies(body).flatMap((leaf) => {
            const copy = leaf.copy;
            if (!copy || isIdentity(planeMap(copy))) return [];
            if (leaf.object.shape.type !== 'box') return [];
            const range = zRange(leaf.object.shape);
            const [start, end] = [constant(range.start.value), constant(range.end.value)];
            const map = leafWorld(details, leaf);
            if (start == null || end == null || !map) return [];
            const along = (z: number) => map.m[1][1] * z + map.o[1];
            const [a, b] = [along(start), along(end)];
            return [
                { id: leaf.object.id, start: Math.min(a, b), end: Math.max(a, b), moved: true }
            ];
        })
    );
}

/**
 * The z range as the model will compute it: the objects' bounding box and
 * the padding, in project length units. `null` without objects.
 */
export function domainExtent(details: ProjectDetails) {
    const spans = [...objectSpans(details), ...copySpans(details)];
    if (!spans.length) return null;
    const box = {
        start: Math.min(...spans.map((span) => span.start)),
        end: Math.max(...spans.map((span) => span.end))
    };
    const before = constant(details.domain.padding.z_min.value) ?? 0;
    const after = constant(details.domain.padding.z_max.value) ?? 0;
    return { box, start: box.start - before, end: box.end + after };
}

/** About `count` round tick positions from `start` to `end`. */
export function ticks(start: number, end: number, count = 6): number[] {
    const span = end - start;
    if (!(span > 0)) return [];
    const raw = span / count;
    const power = 10 ** Math.floor(Math.log10(raw));
    const step = [1, 2, 5, 10].map((f) => f * power).find((s) => s >= raw) ?? raw;
    const first = Math.ceil(start / step) * step;
    const result = [];
    for (let tick = first; tick <= end + step * 1e-9; tick += step) {
        result.push(Math.abs(tick) < step * 1e-9 ? 0 : tick);
    }
    return result;
}

export type Side = 'start' | 'end';

export type Endpoint = {
    id: number;
    side: Side;
    z: number;
    expression: string;
    literal: boolean;
};

const LITERAL = /^\s*[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?\s*$/i;
export const isLiteral = (expression: string) => LITERAL.test(expression);

export function endpoints(details: ProjectDetails): Endpoint[] {
    return objectSpans(details).flatMap((span) => {
        const shape = zRange(objectOf(details, span.id)!.shape);
        return (['start', 'end'] as const).map((side) => ({
            id: span.id,
            side,
            z: span[side],
            expression: shape[side].expression,
            // A moved object's ends are not where its shape says.
            literal: !span.moved && isLiteral(shape[side].expression)
        }));
    });
}

export function niceStep(unitsPerPixel: number, pixels = 8): number {
    const raw = unitsPerPixel * pixels;
    if (!(raw > 0)) return 1;
    const power = 10 ** Math.floor(Math.log10(raw));
    return [1, 2, 5, 10].map((f) => f * power).find((s) => s >= raw) ?? raw;
}

export function formatAt(value: number, step: number): string {
    const digits = Math.max(0, Math.min(12, Math.ceil(-Math.log10(step) + 1e-9)));
    const text = String(Number(value.toFixed(digits)));
    return text === '-0' ? '0' : text;
}

/**
 * Ends at the same place count by side: an object ending where a moving
 * start is lies left of it.
 */
export function dragLimits(
    all: Endpoint[],
    moving: Endpoint[],
    minWidth: number,
    eps = 1e-9
): { min: number; max: number } {
    let min = -Infinity;
    let max = Infinity;
    const movingSet = new Set(moving.map((e) => `${e.id}/${e.side}`));
    for (const m of moving) {
        for (const o of all) {
            if (movingSet.has(`${o.id}/${o.side}`)) continue;
            const gap = o.id === m.id ? minWidth : 0;
            const same = Math.abs(o.z - m.z) <= eps;
            const left = o.z < m.z - eps || (same && o.side === 'end' && m.side === 'start');
            const right = o.z > m.z + eps || (same && o.side === 'start' && m.side === 'end');
            if (left) min = Math.max(min, o.z - m.z + gap);
            if (right) max = Math.min(max, o.z - m.z - gap);
        }
    }
    return { min, max };
}

export function shiftedShapes(
    details: ProjectDetails,
    moving: Endpoint[],
    offset: number,
    precision: number
): Map<number, { start: string; end: string }> {
    const shapes = new Map<number, { start: string; end: string }>();
    for (const end of moving) {
        const object = objectOf(details, end.id)!;
        const range = zRange(object.shape);
        const shape = shapes.get(end.id) ?? {
            start: range.start.expression,
            end: range.end.expression
        };
        shape[end.side] = formatAt(end.z + offset, precision);
        shapes.set(end.id, shape);
    }
    return shapes;
}
