import type { TablePoint } from '$lib/generated/editor/models';

/** How a file's third column gives the loss: ε″ (μ″) or tan δ. */
export type LossColumn = 'imaginary' | 'tan_delta';

/**
 * Reads a dispersion table as CST writes it: per line a frequency, ε′, ε″ or
 * tan δ and, optionally, a weight, separated by spaces, tabs, commas or
 * semicolons. Lines that are empty or start with `#`, `!`, `%` or `//` are
 * skipped. `scale` turns the file's frequencies into Hz. The points come out
 * by increasing frequency.
 */
export function parseTable(text: string, scale: number, loss: LossColumn): TablePoint[] {
    const points: TablePoint[] = [];
    text.split(/\r?\n/).forEach((raw, index) => {
        const line = raw.trim();
        if (!line || /^(#|!|%|\/\/)/.test(line)) return;
        const columns = line.split(/[\s,;]+/).filter(Boolean);
        const where = `line ${index + 1}`;
        if (columns.length < 3 || columns.length > 4) {
            throw new Error(`${where} has ${columns.length} columns, not 3 or 4`);
        }
        const values = columns.map(Number);
        const bad = values.findIndex((value) => !Number.isFinite(value));
        if (bad >= 0) throw new Error(`${where}: “${columns[bad]}” is not a number`);
        const [frequency, real, third, weight = 1] = values;
        if (!(frequency > 0)) throw new Error(`${where}: the frequency must be above 0`);
        if (weight < 0) throw new Error(`${where}: the weight must be 0 or more`);
        points.push({
            frequency: frequency * scale,
            real,
            loss: loss === 'tan_delta' ? real * third : third,
            weight
        });
    });
    if (points.length < 2) throw new Error('a table needs at least two points');
    points.sort((a, b) => a.frequency - b.frequency);
    for (let k = 1; k < points.length; k++) {
        if (points[k].frequency === points[k - 1].frequency) {
            throw new Error(`the frequency ${points[k].frequency / scale} appears twice`);
        }
    }
    return points;
}
