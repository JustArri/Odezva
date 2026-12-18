import { expect, test } from 'bun:test';
import { formatValue } from './units';

test('a value keeps four significant digits and drops trailing zeros', () => {
    expect(formatValue(3.22341)).toBe('3.223');
    expect(formatValue(0.0555556)).toBe('0.05556');
    expect(formatValue(0.2)).toBe('0.2');
    expect(formatValue(1234.56)).toBe('1235');
    expect(formatValue(0)).toBe('0');
});

test('a value has a true minus sign', () => {
    expect(formatValue(-3.22341)).toBe('−3.223');
});

test('a very large or small value has an exponent', () => {
    expect(formatValue(123456)).toBe('1.235e5');
    expect(formatValue(-0.000123)).toBe('−1.23e−4');
});
