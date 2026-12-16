import { expect, test } from 'bun:test';
import { fieldData, valueAt } from './fieldImport';

test('samples pass through and are zero outside them', () => {
    const signal = { start: 1, step: 0.5, values: [0, 1, 4, 9, 16] };
    expect(valueAt(signal, 2)).toBeCloseTo(4);
    expect(valueAt(signal, 0.9)).toBe(0);
    expect(valueAt(signal, 3.1)).toBe(0);
});

test('H moves onto the times of E, missing components are zero', () => {
    const e = { start: 0, step: 1, values: [1, 2, 3, 4] };
    const h = { start: 0.5, step: 1, values: [10, 20, 30, 40] };
    const data = fieldData([e, null], [null, h]);
    expect(data.start).toBe(0);
    expect(data.e.map(([x]) => x).join()).toBe('1,2,3,4');
    expect(data.e.every(([, y]) => y === 0)).toBe(true);
    // Linear data stays linear between samples, away from the ends.
    expect(data.h[2][1]).toBeCloseTo(25);
});
