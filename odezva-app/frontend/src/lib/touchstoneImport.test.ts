import { expect, test } from 'bun:test';
import { parseTouchstone } from './touchstoneImport';

function failure(run: () => unknown): string {
    try {
        run();
    } catch (error) {
        return (error as Error).message;
    }
    return '';
}

test('a version 1 file in MA with its options', () => {
    const port = parseTouchstone('! a load\n# MHz S MA R 75\n100 0.5 90\n200 0.25 -180 ! last\n');
    expect(port.parameter).toBe('s');
    expect(port.reference_impedance).toBe(75);
    expect(port.frequencies.join()).toBe('100000000,200000000');
    expect(port.values[0].re).toBeCloseTo(0, 12);
    expect(port.values[0].im).toBeCloseTo(0.5, 12);
    expect(port.values[1].re).toBeCloseTo(-0.25, 12);
});

test('defaults are GHz, S, MA and 50 Ω; DB and RI read too', () => {
    const port = parseTouchstone('1 0.1 0\n2 0.5 0');
    expect(port.frequencies[0]).toBe(1e9);
    expect(port.reference_impedance).toBe(50);
    expect(port.values[1].re).toBeCloseTo(0.5, 12);
    const db = parseTouchstone('# DB\n1 -20 0\n2 -6.0206 0');
    expect(db.values[0].re).toBeCloseTo(0.1, 12);
    expect(db.values[1].re).toBeCloseTo(0.5, 4);
    const ri = parseTouchstone('# Hz S RI\n1 0.1 0.2\n2 0.3 0.4');
    expect(ri.values[1].im).toBe(0.4);
});

test('version 1 Z is normalized and version 2 is not', () => {
    const one = parseTouchstone('# GHz Z RI R 50\n1 1 0\n2 2 0');
    expect(one.values[0].re).toBe(50);
    const two = parseTouchstone(
        '[Version] 2.0\n# GHz Z RI R 50\n[Number of Ports] 1\n[Network Data]\n1 1 0\n2 2 0\n[End]'
    );
    expect(two.values[0].re).toBe(1);
});

test('two ports and bad numbers are refused', () => {
    expect(
        failure(() => parseTouchstone('[Number of Ports] 2\n1 0 0\n2 0 0')).includes('2 ports')
    ).toBe(true);
    expect(failure(() => parseTouchstone('1 0 x\n2 0 0')).includes('line 1')).toBe(true);
    expect(failure(() => parseTouchstone('2 0 0\n1 0 0')).includes('increase')).toBe(true);
});
