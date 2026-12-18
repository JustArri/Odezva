import { expect, test } from 'bun:test';
import { vectorColor } from '$lib/vectorColormaps';

test('RGB maps signed components about gray', () => {
    expect(vectorColor(0, 0, 0, 1, 'rgb', false)).toEqual([128, 128, 128]);
    expect(vectorColor(1, -1, 0, 1, 'rgb', false)).toEqual([255, 0, 128]);
    expect(vectorColor(-0.5, 0, 2, 1, 'rgb_abs', false)).toEqual([128, 0, 255]);
});

test('direction gives hue in x–y and fades weak fields', () => {
    // +x is red, +y a quarter turn on (yellow-green), −x cyan.
    expect(vectorColor(1, 0, 0, 1, 'direction_only', false)).toEqual([255, 0, 0]);
    expect(vectorColor(-1, 0, 0, 1, 'direction_only', false)).toEqual([0, 255, 255]);
    // Toward +z lighter, −z darker.
    const up = vectorColor(0.1, 0, 1, 1, 'direction_only', false);
    const down = vectorColor(0.1, 0, -1, 1, 'direction_only', false);
    expect(up.reduce((a, b) => a + b) > 600).toBe(true);
    expect(down.reduce((a, b) => a + b) < 100).toBe(true);
    // Half strength halfway to the surface.
    expect(vectorColor(0.5, 0, 0, 1, 'direction', true)).toEqual([138, 14, 17]);
});
