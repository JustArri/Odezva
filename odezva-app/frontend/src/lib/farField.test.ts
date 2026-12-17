import { expect, test } from 'bun:test';
import { beamwidth, decibels, phiCut, thetaCut } from './farField';

const degrees = (values: number[]) => Float64Array.from(values, (v) => (v * Math.PI) / 180);

// θ 0, 90, 180 by φ 0, 90, 180, 270: each value 10 θ-row + φ-column.
const theta = degrees([0, 90, 180]);
const phi = degrees([0, 90, 180, 270]);
const values = Float64Array.from({ length: 12 }, (_, i) => 10 * Math.floor(i / 4) + (i % 4));

test('a φ cut runs θ over the opposite side, negative, then over its own', () => {
    const cut = phiCut(theta, phi, values, 90);
    expect(cut.angles).toEqual([-180, -90, 0, 90, 180]);
    expect(cut.values).toEqual([23, 13, 1, 11, 21]);
});

test('a θ cut runs φ around and closes', () => {
    const cut = thetaCut(theta, phi, values, 80);
    expect(cut.angles).toEqual([0, 90, 180, 270, 360]);
    expect(cut.values).toEqual([10, 11, 12, 13, 10]);
});

test("a short dipole's 3 dB beamwidth is 90°", () => {
    const angles = Array.from({ length: 181 }, (_, i) => i);
    const power = Float64Array.from(angles, (a) => Math.sin((a * Math.PI) / 180) ** 2);
    const width = beamwidth({ angles, values: Array.from(decibels(power, true)) });
    expect(width).toBeCloseTo(90, 0);
});
