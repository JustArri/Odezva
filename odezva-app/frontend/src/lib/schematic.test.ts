import { expect, test } from 'bun:test';
import type { SymbolKind } from './loadSymbols';
import { glyph } from './schematic';

/** Where a glyph's fills sit along the axis, on average. */
const fillCenter = (fills: [number, number][][]) => {
    const xs = fills.flat().map(([x]) => x);
    return xs.reduce((a, b) => a + b, 0) / xs.length;
};

test("a reversed diode's triangle and bar swap ends", () => {
    const forward = glyph({ type: 'diode', reverse: false });
    const back = glyph({ type: 'diode', reverse: true });
    // The bar is the second stroke: at the cathode, ahead of the triangle.
    expect(forward.lines[1][0][0] > 0).toBe(true);
    expect(back.lines[1][0][0] < 0).toBe(true);
    expect(fillCenter(forward.fills) < fillCenter(back.fills)).toBe(true);
});

test("a port's and a current source's arrows point the way they drive", () => {
    for (const type of ['port', 'current'] as const) {
        const tip = (reverse: boolean) => glyph({ type, reverse }).fills[0][0][0];
        expect(tip(false) > 0).toBe(true);
        expect(tip(true) < 0).toBe(true);
    }
});

test('a circuit block marks its pin; a Touchstone block has none', () => {
    expect(glyph({ type: 'block' }).fills).toEqual([]);
    const pin = (reverse: boolean) => fillCenter(glyph({ type: 'block', reverse }).fills);
    // At `position`, the glyph's start, unless reversed.
    expect(pin(false) < 0).toBe(true);
    expect(pin(true) > 0).toBe(true);
});

test('every glyph stays within its length', () => {
    const kinds: SymbolKind[] = [
        { type: 'rlc', parts: ['r', 'l', 'c'], parallel: false },
        { type: 'rlc', parts: ['r', 'l', 'c'], parallel: true },
        { type: 'voltage', reverse: false }
    ];
    for (const kind of kinds) {
        const xs = glyph(kind)
            .lines.flat()
            .map(([x]) => x);
        expect(Math.min(...xs)).toBeCloseTo(-0.5);
        expect(Math.max(...xs)).toBeCloseTo(0.5);
    }
});
