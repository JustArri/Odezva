/**
 * What `interp` and `spline` give, as the editor computes them
 * (expressions/numeric.rs), for drawing a table's curve.
 */
export type LookupKind = 'interp' | 'spline';

/** Whether `keys` can be looked up along: two or more, strictly monotone. */
export function isKeyColumn(keys: number[]): boolean {
    if (keys.length < 2) return false;
    const rising = keys[1] > keys[0];
    return keys.every((key, i) => i === 0 || (rising ? key > keys[i - 1] : key < keys[i - 1]));
}

/**
 * `values` at `x` along a key column: straight lines between rows, or a
 * Catmull–Rom cubic through them; `null` outside the keys' range.
 */
export function lookup(
    kind: LookupKind,
    x: number,
    keys: number[],
    values: number[]
): number | null {
    const n = keys.length;
    const rising = keys[n - 1] > keys[0];
    const [low, high] = rising ? [keys[0], keys[n - 1]] : [keys[n - 1], keys[0]];
    if (!(x >= low && x <= high)) return null;
    let i = 0;
    while (i < n - 2 && (rising ? keys[i + 1] <= x : keys[i + 1] >= x)) i += 1;
    const h = keys[i + 1] - keys[i];
    const t = (x - keys[i]) / h;
    if (kind === 'interp') return values[i] + (values[i + 1] - values[i]) * t;
    const slope = (j: number) => {
        const a = Math.max(j - 1, 0);
        const b = Math.min(j + 1, n - 1);
        return (values[b] - values[a]) / (keys[b] - keys[a]);
    };
    const t2 = t * t;
    const t3 = t2 * t;
    return (
        (2 * t3 - 3 * t2 + 1) * values[i] +
        (t3 - 2 * t2 + t) * h * slope(i) +
        (-2 * t3 + 3 * t2) * values[i + 1] +
        (t3 - t2) * h * slope(i + 1)
    );
}

/**
 * A table typed or pasted as text: one row a line, cells split by tabs,
 * or else commas or semicolons, or else spaces. A first
 * line of names that are not all numbers gives the columns.
 */
export function parseTableText(text: string): { columns: string[] | null; rows: string[][] } {
    const lines = text
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line && !line.startsWith('#'));
    // Tabs first, so a cell such as `min(a, b)` keeps its comma.
    const separator = lines.some((line) => line.includes('\t'))
        ? /\t/
        : lines.some((line) => /[,;]/.test(line))
          ? /\s*[,;]\s*/
          : /\s+/;
    const cells = lines.map((line) => line.split(separator).map((cell) => cell.trim()));
    const header =
        cells.length > 0 && cells[0].some((cell) => !Number.isFinite(Number(cell)))
            ? cells[0].every((cell) => /^[A-Za-z][A-Za-z0-9_]*$/.test(cell))
            : false;
    return header ? { columns: cells[0], rows: cells.slice(1) } : { columns: null, rows: cells };
}

/** A table as text, its columns' names first, cells split by tabs. */
export function tableText(columns: string[], rows: string[][]): string {
    return [columns, ...rows].map((row) => row.join('\t')).join('\n');
}
