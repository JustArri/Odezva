import type {
    Axis,
    Dimension,
    PointExprInfo,
    PointString,
    ProjectDetails,
    RegionString
} from '$lib/generated/editor/models';
import { domainExtent } from '$lib/geometry';
import { extent2d } from '$lib/shapes';
import { extent3d } from '$lib/solids';
import { lengthScale } from '$lib/units';

const axesByDimension: Record<Dimension, Axis[]> = {
    one: ['z'],
    two: ['x', 'z'],
    three: ['x', 'y', 'z']
};

/** The axes a point of a project of `dimension` gives. */
export const axesOf = (dimension: Dimension): Axis[] => axesByDimension[dimension];

export type Ranges = Partial<Record<Axis, [number, number]>>;

/**
 * The objects' bounding box per axis of the project, in project length
 * units: `null` without objects or while one has no constant bounds.
 */
export function objectRanges(details: ProjectDetails): Ranges | null {
    switch (details.domain.dimension) {
        case 'one': {
            const extent = domainExtent(details);
            return extent ? { z: [extent.box.start, extent.box.end] } : null;
        }
        case 'two': {
            const extent = extent2d(details);
            return extent ? { x: extent.box.x, z: extent.box.z } : null;
        }
        case 'three': {
            const extent = extent3d(details);
            if (!extent) return null;
            const { min, max } = extent.box;
            return { x: [min[0], max[0]], y: [min[1], max[1]], z: [min[2], max[2]] };
        }
    }
}

/**
 * The simulated domain per axis: the objects' box and the padding, in project length units;
 * `null` as for `objectRanges`.
 */
export function domainRanges(details: ProjectDetails): Ranges | null {
    switch (details.domain.dimension) {
        case 'one': {
            const extent = domainExtent(details);
            return extent ? { z: [extent.start, extent.end] } : null;
        }
        case 'two': {
            const extent = extent2d(details);
            return extent ? { x: extent.outer.x, z: extent.outer.z } : null;
        }
        case 'three': {
            const extent = extent3d(details);
            if (!extent) return null;
            const { min, max } = extent.outer;
            return { x: [min[0], max[0]], y: [min[1], max[1]], z: [min[2], max[2]] };
        }
    }
}

const format = (value: number) => String(Number(value.toPrecision(6)));

function pointWith(details: ProjectDetails, at: (range: [number, number]) => number): PointString {
    const ranges = objectRanges(details);
    return Object.fromEntries(
        axesOf(details.domain.dimension).map((axis) => {
            const range = ranges?.[axis];
            return [axis, range ? format(at(range)) : '0'];
        })
    );
}

/** The middle of the objects, to place something new at. */
export const middlePoint = (details: ProjectDetails): PointString =>
    pointWith(details, ([start, end]) => (start + end) / 2);

/**
 * Where something new that spans a path ends in 3D: 1 mm along z from the
 * middle, so that a new element, port or source has an edge to sit on.
 * Elsewhere none.
 */
export function pathEnd(
    details: ProjectDetails,
    from: PointString = middlePoint(details)
): PointString | undefined {
    if (details.domain.dimension !== 'three') return undefined;
    const step = 1e-3 / lengthScale[details.units.length];
    return { ...from, z: format(Number(from.z) + step) };
}

/** A node's origin, in its own frame: where something new put in it starts. */
export const originPoint = (details: ProjectDetails): PointString =>
    Object.fromEntries(axesOf(details.domain.dimension).map((axis) => [axis, '0']));

/** The objects' bounding box, to start a region from; 0 to 1 without objects. */
export function boxRegion(details: ProjectDetails): RegionString {
    if (!objectRanges(details)) {
        const unit = (value: string) =>
            Object.fromEntries(axesOf(details.domain.dimension).map((axis) => [axis, value]));
        return { min: unit('0'), max: unit('1') };
    }
    return {
        min: pointWith(details, ([start]) => start),
        max: pointWith(details, ([, end]) => end)
    };
}

/**
 * A point's expressions as a source, in the axes of `dimension`; an
 * anchored point keeps its anchor and leaves its absent offsets out.
 */
export function pointSource(point: PointExprInfo, dimension: Dimension): PointString {
    const axes = axesOf(dimension).filter((axis) => !point.anchor || point[axis]);
    const source: PointString = Object.fromEntries(
        axes.map((axis) => [axis, point[axis]?.expression ?? '0'])
    );
    if (point.anchor) source.anchor = point.anchor;
    return source;
}

/** A point for lists: `z = 3` in 1D, `(1, 2, 3)` in 2D and 3D. */
export function pointText(point: PointExprInfo, dimension: Dimension): string {
    const axes = axesOf(dimension);
    const missing = point.anchor ? '0' : '?';
    const text = (axis: Axis) => point[axis]?.expression ?? missing;
    const plain =
        axes.length === 1 ? `${axes[0]} = ${text(axes[0])}` : `(${axes.map(text).join(', ')})`;
    return point.anchor ? `${point.anchor.at ?? 'origin'} + ${plain}` : plain;
}

/** A region `half` either side of the objects' middle along each axis. */
export function regionAroundMiddle(
    details: ProjectDetails,
    half: number,
    middle: PointString = middlePoint(details)
): RegionString {
    const shift = (sign: number) =>
        Object.fromEntries(
            Object.entries(middle).map(([axis, value]) => [
                axis,
                format(Number(value) + sign * half)
            ])
        );
    return { min: shift(-1), max: shift(1) };
}

/** A region for lists: `z 0 to 1` in 1D, `(0, 0) to (1, 1)` in 2D and 3D. */
export function regionText(
    region: { min: PointExprInfo; max: PointExprInfo },
    dimension: Dimension
): string {
    const axes = axesOf(dimension);
    if (axes.length === 1) {
        const axis = axes[0];
        return `${axis} ${region.min[axis]?.expression ?? '?'} to ${region.max[axis]?.expression ?? '?'}`;
    }
    return `${pointText(region.min, dimension)} to ${pointText(region.max, dimension)}`;
}

/**
 * A copy of `point` moved `k` millimeters along x, as a new port's path
 * starts beside the one before.
 */
export function besidePoint(details: ProjectDetails, point: PointString, k: number): PointString {
    const step = format((k * 1e-3) / lengthScale[details.units.length]);
    return { ...point, x: point.x ? `${point.x} + ${step}` : step };
}
