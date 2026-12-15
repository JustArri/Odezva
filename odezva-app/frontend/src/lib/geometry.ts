import type { ExpressionValue, ProjectDetails } from '$lib/generated/models';

export const constant = (value: ExpressionValue): number | null =>
    value.kind === 'value' ? value.value : null;

export type Span = { id: number; start: number; end: number };

/** Objects with constant, ordered bounds, in project length units. */
export function objectSpans(details: ProjectDetails): Span[] {
    return details.objects.flatMap((object) => {
        const start = constant(object.shape.start.value);
        const end = constant(object.shape.end.value);
        return start != null && end != null && start < end ? [{ id: object.id, start, end }] : [];
    });
}

/**
 * The z range as the model will compute it: the objects' bounding box and
 * the padding, in project length units. `null` without objects.
 */
export function domainExtent(details: ProjectDetails) {
    const spans = objectSpans(details);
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
