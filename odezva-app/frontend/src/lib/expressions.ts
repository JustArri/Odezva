import type { ExpressionValue, ParameterInfo } from '$lib/generated/editor/models';
import { formatNumber } from '$lib/units';

export type CompletionKind = 'parameter' | 'function' | 'constant' | 'variable' | 'table';

/** A table's name and columns, which `interp` and `spline` read. */
export type TableColumns = { name: string; columns: string[] };

export type Completion = {
    label: string;
    kind: CompletionKind;
    /** What is inserted; functions add `(`. */
    insert: string;
    detail: string;
};

/** Built-in constants, in SI units (expressions/ast.rs). */
const constants: [string, string][] = [
    ['PI', 'π'],
    ['TAU', '2π'],
    ['E', "Euler's number"],
    ['C_0', 'speed of light, m/s'],
    ['EPSILON_0', 'vacuum permittivity, F/m'],
    ['MU_0', 'vacuum permeability, H/m'],
    ['Z_0', 'vacuum impedance, Ω']
];

const oneArgument = [
    'abs',
    'sqrt',
    'cbrt',
    'exp',
    'exp2',
    'ln',
    'log2',
    'log10',
    'sin',
    'cos',
    'tan',
    'asin',
    'acos',
    'atan',
    'sinh',
    'cosh',
    'tanh',
    'asinh',
    'acosh',
    'atanh',
    'floor',
    'ceil',
    'round',
    'trunc',
    'fract',
    'signum'
];
const twoArguments = ['atan2', 'hypot', 'min', 'max', 'pow', 'log'];

/** Board transmission lines, by their arguments; `t`, a thickness, may be left out. */
const lineFunctions: [string, string][] = [
    ['microstrip_z', 'microstrip_z(w, h, er, t?): Ω'],
    ['microstrip_w', 'microstrip_w(z0, h, er, t?): width'],
    ['eps_eff_microstrip', 'eps_eff_microstrip(w, h, er, t?)'],
    ['cpw_z', 'cpw_z(w, gap, h, er, t?): Ω, no ground below'],
    ['cpw_w', 'cpw_w(z0, gap, h, er, t?): width, no ground below'],
    ['eps_eff_cpw', 'eps_eff_cpw(w, gap, h, er, t?)'],
    ['cpwg_z', 'cpwg_z(w, gap, h, er, t?): Ω, grounded'],
    ['cpwg_w', 'cpwg_w(z0, gap, h, er, t?): width, grounded'],
    ['eps_eff_cpwg', 'eps_eff_cpwg(w, gap, h, er, t?)'],
    ['stripline_z', 'stripline_z(w, b, er, t?): Ω, centered'],
    ['stripline_w', 'stripline_w(z0, b, er, t?): width, centered'],
    ['stripline_offset_z', 'stripline_offset_z(w, h1, h2, er, t?): Ω'],
    ['stripline_offset_w', 'stripline_offset_w(z0, h1, h2, er, t?): width'],
    ['coupled_microstrip_z_odd', 'coupled_microstrip_z_odd(w, s, h, er): Ω'],
    ['coupled_microstrip_z_even', 'coupled_microstrip_z_even(w, s, h, er): Ω'],
    ['coupled_microstrip_w', 'coupled_microstrip_w(z_diff, s, h, er): width'],
    ['coupled_stripline_z_odd', 'coupled_stripline_z_odd(w, s, b, er): Ω'],
    ['coupled_stripline_z_even', 'coupled_stripline_z_even(w, s, b, er): Ω'],
    ['coupled_stripline_w', 'coupled_stripline_w(z_diff, s, b, er): width']
];

/** Variables, in the project's units where a field allows them. */
const variables: [string, string][] = [
    ['$t', 'time'],
    ['$x', 'position x'],
    ['$y', 'position y'],
    ['$z', 'position z'],
    ['$i', "copy's place in an array, first direction"],
    ['$j', "copy's place in an array, second direction"],
    ['$k', "copy's place in an array, third direction"],
    ['$n', "copy's number in a mirror, polar or symmetric node"],
    ['$m', "copy's state in a masked array"],
    ['$u', "a stretch's parameter, along its range"]
];

const builtins: Completion[] = [
    ...constants.map(
        ([label, detail]): Completion => ({
            label,
            kind: 'constant',
            insert: label,
            detail
        })
    ),
    ...oneArgument.map(
        (label): Completion => ({
            label,
            kind: 'function',
            insert: `${label}(`,
            detail: `${label}(x)`
        })
    ),
    ...twoArguments.map(
        (label): Completion => ({
            label,
            kind: 'function',
            insert: `${label}(`,
            detail: label === 'log' ? 'log(x, base)' : `${label}(a, b)`
        })
    ),
    ...lineFunctions.map(
        ([label, detail]): Completion => ({
            label,
            kind: 'function',
            insert: `${label}(`,
            detail
        })
    ),
    ...['interp', 'spline'].map(
        (label): Completion => ({
            label,
            kind: 'function',
            insert: `${label}(`,
            detail: `${label}(x, table.key, table.value)`
        })
    )
];

/** A short text for a value: `1.5`, `varies with $t`, or the error. */
export function describeValue(value: ExpressionValue, unit = ''): string {
    switch (value.kind) {
        case 'value':
            return `${formatNumber(value.value)}${unit ? ` ${unit}` : ''}`;
        case 'varying':
            return `varies with ${variableNames(value).join(', ')}`;
        case 'unevaluated':
            return 'not evaluated';
        case 'error':
            return value.message;
    }
}

export function variableNames(value: Extract<ExpressionValue, { kind: 'varying' }>): string[] {
    const { time, x, y, z, i, j, k, n, m, u } = value.variables;
    return [
        time && '$t',
        x && '$x',
        y && '$y',
        z && '$z',
        i && '$i',
        j && '$j',
        k && '$k',
        n && '$n',
        m && '$m',
        u && '$u'
    ].filter(Boolean) as string[];
}

/**
 * Completions for the word that ends at `cursor`: the range it covers and
 * the candidates, best first. Nothing when the cursor is not in a word.
 */
export function complete(
    text: string,
    cursor: number,
    parameters: ParameterInfo[],
    exclude?: string,
    tables: TableColumns[] = []
): { from: number; to: number; items: Completion[] } | null {
    const before = text.slice(0, cursor);
    // After `table.`: its columns.
    const column = /([A-Za-z][A-Za-z0-9_]*)\.([A-Za-z0-9_]*)$/.exec(before);
    const table = column && tables.find((entry) => entry.name === column[1]);
    if (column && table) {
        let end = cursor;
        while (end < text.length && /[A-Za-z0-9_]/.test(text[end])) end += 1;
        const from = cursor - column[2].length;
        const items = table.columns
            .filter((name) => name.toLowerCase().startsWith(column[2].toLowerCase()))
            .filter((name) => name !== column[2])
            .map(
                (name): Completion => ({
                    label: name,
                    kind: 'table',
                    insert: name,
                    detail: `column of ${table.name}`
                })
            );
        return items.length ? { from, to: end, items } : null;
    }
    const match = /\$?[A-Za-z][A-Za-z0-9_]*$|\$$/.exec(before);
    if (!match) return null;
    // A word glued to a number (`2e5`) is not an identifier.
    const previous = before[match.index - 1];
    if (previous && /[0-9.]/.test(previous)) return null;
    let to = cursor;
    while (to < text.length && /[A-Za-z0-9_]/.test(text[to])) to += 1;
    const word = match[0];
    const lower = word.toLowerCase();

    const candidates: Completion[] = word.startsWith('$')
        ? variables.map(([label, detail]) => ({ label, kind: 'variable', insert: label, detail }))
        : [
              ...parameters
                  .filter((parameter) => parameter.name !== exclude)
                  .map(
                      (parameter): Completion => ({
                          label: parameter.name,
                          kind: 'parameter',
                          insert: parameter.name,
                          detail: describeValue(parameter.value)
                      })
                  ),
              ...tables.map(
                  (entry): Completion => ({
                      label: entry.name,
                      kind: 'table',
                      insert: `${entry.name}.`,
                      detail: `table: ${entry.columns.join(', ')}`
                  })
              ),
              ...builtins
          ];
    const rank = (item: Completion) => {
        const label = item.label.toLowerCase();
        if (label.startsWith(lower)) return 0;
        if (label.includes(lower)) return 1;
        return -1;
    };
    // A word that already names something is offered only longer names
    // that start with it: Tab must not turn `er` into `interp(`.
    const exact = candidates.some((item) => item.label === word);
    const items = candidates
        .map((item) => ({ item, rank: rank(item) }))
        .filter(({ rank, item }) => rank >= 0 && item.label !== word && !(exact && rank > 0))
        .sort((a, b) => a.rank - b.rank)
        .map(({ item }) => item)
        .slice(0, 12);
    return items.length ? { from: match.index, to, items } : null;
}
