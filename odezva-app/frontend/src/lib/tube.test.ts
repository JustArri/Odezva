import { expect, test } from 'bun:test';
import {
    lineBounds,
    lineEnds,
    lineMiddle,
    pieceLength,
    tubeContains,
    tubeLine,
    tubeStations
} from '$lib/tube';

test('a fillet rounds the corner with an arc that meets both edges', () => {
    const line = tubeLine([{ at: [0, 0, 0] }, { at: [10, 0, 0], fillet: 3 }, { at: [10, 10, 0] }])!;
    expect(line.pieces.map((piece) => piece.kind)).toEqual(['segment', 'arc', 'segment']);
    const length = line.pieces.reduce((sum, piece) => sum + pieceLength(piece), 0);
    expect(length).toBeCloseTo(14 + (3 * Math.PI) / 2, 9);
    const [half] = lineMiddle(line);
    expect(Math.hypot(half[0] - 7, half[1] - 3)).toBeCloseTo(3, 9);
    const [[start, out], [end, on]] = lineEnds(line);
    expect(start).toEqual([0, 0, 0]);
    expect(out.map((v) => v + 0)).toEqual([-1, 0, 0]);
    expect(end).toEqual([10, 10, 0]);
    expect(on[1]).toBeCloseTo(1, 12);
    const { min, max } = lineBounds(line);
    expect(max[0]).toBeCloseTo(10, 12);
    expect(min[1]).toBeCloseTo(0, 12);
    // The corner lies past the arc; the arc's middle inside a tube of 1.
    expect(tubeContains(line, 1, false, [10, 0, 0])).toBe(false);
    expect(tubeContains(line, 1, false, [7 + 3 * Math.SQRT1_2, 3 - 3 * Math.SQRT1_2, 0.9])).toBe(
        true
    );
});

test('flat ends cut square; round ends close in rings to a point', () => {
    const line = tubeLine([{ at: [0, 0, 0] }, { at: [0, 0, 5] }])!;
    expect(tubeContains(line, 1, true, [0, 0, -0.5])).toBe(false);
    expect(tubeContains(line, 1, false, [0, 0, -0.5])).toBe(true);
    const round = tubeStations(line, 1, false);
    expect(round[0].radius).toBeCloseTo(0, 12);
    expect(round[round.length - 1].radius).toBeCloseTo(0, 12);
    expect(tubeStations(line, 1, true)).toHaveLength(2);
});

test('an arc through a point, a closed ring, and lines refused', () => {
    const arc = tubeLine([{ at: [1, 0, 0] }, { at: [-1, 0, 0], through: [0, 0, 1] }])!;
    expect(arc.pieces[0].kind).toBe('arc');
    expect(lineBounds(arc).max[2]).toBeCloseTo(1, 12);
    const ring = tubeLine([
        { at: [0, 0, 0] },
        { at: [4, 0, 0] },
        { at: [0, 4, 0] },
        { at: [0, 0, 0] }
    ])!;
    expect(ring.closed).toBe(true);
    expect(tubeLine([{ at: [0, 0, 0] }, { at: [0, 0, 0] }])).toBeNull();
    expect(
        tubeLine([{ at: [0, 0, 0] }, { at: [1, 0, 0], fillet: 5 }, { at: [1, 1, 0] }])
    ).toBeNull();
});
