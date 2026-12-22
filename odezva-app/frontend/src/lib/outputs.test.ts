import { expect, test } from 'bun:test';
import { pointText, regionText } from './outputs';

const e = (expression: string) => ({ expression });

test('a 1D point and region give z alone', () => {
    expect(pointText({ z: e('20') }, 'mm')).toBe('z = 20 mm');
    expect(regionText({ z: e('0') }, { z: e('a') }, 'mm')).toBe('z = 0 to a mm');
});

test('a 2D point and region give x and z', () => {
    expect(pointText({ x: e('5'), z: e('20') }, 'mm')).toBe('x = 5, z = 20 mm');
    expect(regionText({ x: e('0'), z: e('1') }, { x: e('5'), z: e('2') }, 'mm')).toBe(
        'x = 0 to 5, z = 1 to 2 mm'
    );
});

test('a value a snapshot fixes shows as a number', () => {
    const fixed = (expression: string, value: number) => ({
        expression,
        value: { kind: 'value' as const, value }
    });
    expect(regionText({ z: fixed('b / 2', 5.08) }, { z: fixed('b / 2', 5.08) }, 'mm')).toBe(
        'z = 5.08 mm'
    );
});
