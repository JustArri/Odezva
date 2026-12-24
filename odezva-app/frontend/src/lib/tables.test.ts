import { expect, test } from 'bun:test';
import { isKeyColumn, lookup, parseTableText, tableText } from './tables';

const keys = [0, 1, 2, 4];
const values = [1, 3, 5, 5];

test('interp joins rows by lines and refuses outside the keys', () => {
    expect(lookup('interp', 0.5, keys, values)).toBe(2);
    expect(lookup('interp', 4, keys, values)).toBe(5);
    expect(lookup('interp', 4.5, keys, values)).toBe(null);
});

test('spline passes through rows and matches the editor between them', () => {
    expect(lookup('spline', 1, keys, values)).toBe(3);
    // As the engine's test: the slope at 2 carries the rise before it.
    expect(lookup('spline', 3, keys, values)).toBeCloseTo(5 + 1 / 6, 12);
});

test('falling keys look up too', () => {
    expect(lookup('interp', 1.5, [3, 2, 1, 0], [0, 1, 0, 1])).toBe(0.5);
    expect(isKeyColumn([3, 2, 1])).toBe(true);
    expect(isKeyColumn([1, 3, 3])).toBe(false);
});

test('a header line names the columns', () => {
    expect(parseTableText('x\tw\n0\t1\n10\tw1\n')).toEqual({
        columns: ['x', 'w'],
        rows: [
            ['0', '1'],
            ['10', 'w1']
        ]
    });
});

test('numbers only are rows, split by commas or spaces', () => {
    expect(parseTableText('0, 1\n2, 3')).toEqual({
        columns: null,
        rows: [
            ['0', '1'],
            ['2', '3']
        ]
    });
    expect(parseTableText('0 1\n2 3').rows).toEqual([
        ['0', '1'],
        ['2', '3']
    ]);
});

test('text round-trips', () => {
    const text = tableText(['a', 'b'], [['1', '2 * w']]);
    expect(parseTableText(text)).toEqual({ columns: ['a', 'b'], rows: [['1', '2 * w']] });
});
