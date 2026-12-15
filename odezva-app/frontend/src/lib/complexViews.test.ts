import { expect, test } from 'bun:test';
import { groupDelay, impedance, unwrap, vswr, type ComplexSeries } from './complexViews';

function from(values: [number, number][]): ComplexSeries {
    return {
        re: Float64Array.from(values, ([re]) => re),
        im: Float64Array.from(values, ([, im]) => im)
    };
}

test('unwrapping removes the 2π jumps of a steady phase ramp', () => {
    const ramp = Array.from({ length: 50 }, (_, i) => -0.5 * i);
    const wrapped = ramp.map((phase) => Math.atan2(Math.sin(phase), Math.cos(phase)));
    const unwrapped = unwrap(wrapped);
    ramp.forEach((phase, i) => expect(unwrapped[i]).toBeCloseTo(phase, 12));
});

test('a delay line has its delay as group delay', () => {
    // e^{-j2πfτ} with τ = 1.5 ns, over 1–10 GHz: the phase wraps many times.
    const tau = 1.5e-9;
    const frequencies = Array.from({ length: 101 }, (_, i) => 1e9 + i * 9e7);
    const line = from(
        frequencies.map((f) => [Math.cos(2 * Math.PI * f * tau), -Math.sin(2 * Math.PI * f * tau)])
    );
    for (const value of groupDelay(line, frequencies)) expect(value).toBeCloseTo(tau, 15);
});

test('reflections give their VSWR and the impedance they stand for', () => {
    // 100 Ω and 25 Ω on 50 Ω: Γ = ±1/3, VSWR 2; a short has no VSWR.
    const reflections = from([
        [1 / 3, 0],
        [-1 / 3, 0],
        [-1, 0]
    ]);
    const ratios = vswr(reflections);
    expect(ratios[0]).toBeCloseTo(2, 12);
    expect(ratios[1]).toBeCloseTo(2, 12);
    expect(Number.isNaN(ratios[2])).toBe(true);
    const z = impedance(reflections, 50);
    expect(z.re[0]).toBeCloseTo(100, 10);
    expect(z.re[1]).toBeCloseTo(25, 10);
    expect(z.re[2]).toBeCloseTo(0, 10);
    // j50 on 50 Ω: Γ = (j − 1)/(j + 1) = j.
    const inductive = impedance(from([[0, 1]]), 50);
    expect(inductive.re[0]).toBeCloseTo(0, 10);
    expect(inductive.im[0]).toBeCloseTo(50, 10);
});
