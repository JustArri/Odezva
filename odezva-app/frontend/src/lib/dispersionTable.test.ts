import { expect, test } from 'bun:test';
import { parseTable } from './dispersionTable';

/** The message `run` throws, or '' when it does not. */
function failure(run: () => unknown): string {
    try {
        run();
    } catch (error) {
        return (error as Error).message;
    }
    return '';
}

test('columns may be separated by spaces, tabs, commas or semicolons', () => {
    const points = parseTable(
        '# f eps1 eps2\n2 2.2 1.6\n1;2.5;0.5;3\n\n3,\t1.8 0.4',
        1e9,
        'imaginary'
    );
    expect(points.map((point) => point.frequency).join()).toBe('1000000000,2000000000,3000000000');
    expect(JSON.stringify(points[0])).toBe(
        JSON.stringify({ frequency: 1e9, real: 2.5, loss: 0.5, weight: 3 })
    );
    expect(points[1].weight).toBe(1);
});

test('a loss tangent becomes the imaginary part', () => {
    const [point] = parseTable('1 4 0.02\n2 4 0.02', 1, 'tan_delta');
    expect(point.loss).toBeCloseTo(0.08, 12);
});

test('bad lines are refused with their number', () => {
    expect(failure(() => parseTable('1 2 3\n2 x 3', 1, 'imaginary')).includes('line 2')).toBe(true);
    expect(failure(() => parseTable('1 2\n2 3', 1, 'imaginary')).includes('columns')).toBe(true);
    expect(failure(() => parseTable('1 2 3\n1 3 4', 1, 'imaginary')).includes('twice')).toBe(true);
    expect(failure(() => parseTable('1 2 3', 1, 'imaginary')).includes('two points')).toBe(true);
});
