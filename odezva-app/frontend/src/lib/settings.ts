import type { Quantity, SettingSpec, SolverInfo } from '$lib/generated/runtime/models';
import type {
    ExpressionValue,
    SettingValueExprInfo,
    SettingValueString,
    Units
} from '$lib/generated/editor/models';
import {
    formatNumber,
    capacitanceScale,
    capacitanceUnits,
    frequencyScale,
    frequencyUnits,
    inductanceScale,
    inductanceUnits,
    lengthScale,
    lengthUnits,
    timeScale,
    timeUnits
} from '$lib/units';

const siUnits: Record<Quantity, string> = {
    dimensionless: '',
    length: 'm',
    frequency: 'Hz',
    time: 's',
    conductivity: 'S/m',
    magnetic_conductivity: 'Ω/m',
    electric_field: 'V/m',
    impedance: 'Ω',
    angle: 'rad',
    inductance: 'H',
    capacitance: 'F',
    voltage: 'V',
    current: 'A'
};

/** How a quantity is written in the project: its unit symbol and how many SI units one is. */
export function projectUnit(quantity: Quantity, units: Units): { symbol: string; scale: number } {
    switch (quantity) {
        case 'length':
            return { symbol: lengthUnits[units.length], scale: lengthScale[units.length] };
        case 'frequency':
            return {
                symbol: frequencyUnits[units.frequency],
                scale: frequencyScale[units.frequency]
            };
        case 'time':
            return { symbol: timeUnits[units.time], scale: timeScale[units.time] };
        case 'angle':
            return { symbol: '°', scale: Math.PI / 180 };
        case 'inductance': {
            const unit = units.inductance ?? 'nH';
            return { symbol: inductanceUnits[unit], scale: inductanceScale[unit] };
        }
        case 'capacitance': {
            const unit = units.capacitance ?? 'pF';
            return { symbol: capacitanceUnits[unit], scale: capacitanceScale[unit] };
        }
        default:
            return { symbol: siUnits[quantity], scale: 1 };
    }
}

/** The unit to show beside a setting's input. */
export function settingUnit(spec: SettingSpec, units: Units): string {
    if (spec.kind.type !== 'number') return '';
    return spec.kind.unit ?? projectUnit(spec.kind.quantity, units).symbol;
}

/** The default as the setup would write it, in project units. */
export function defaultSource(spec: SettingSpec, units: Units): string {
    switch (spec.kind.type) {
        case 'number':
            return formatNumber(spec.kind.default / projectUnit(spec.kind.quantity, units).scale);
        case 'integer':
            return String(spec.kind.default);
        case 'choice':
            return spec.kind.default;
    }
}

/** The default for display: "20", "0.01 mm", "Energy has decayed". */
export function describeDefault(spec: SettingSpec, units: Units): string {
    if (spec.kind.type === 'choice') {
        const value = spec.kind.default;
        return spec.kind.options.find((option) => option.value === value)?.label ?? value;
    }
    const unit = settingUnit(spec, units);
    return `${defaultSource(spec, units)}${unit ? ` ${unit}` : ''}`;
}

type Given = Record<string, SettingValueExprInfo | SettingValueString>;

/** The option a choice setting has: given, or its default. */
export function chosen(spec: SettingSpec, given: Given | undefined): string | undefined {
    if (spec.kind.type !== 'choice') return undefined;
    const value = given?.[spec.key];
    return typeof value === 'object' && 'choice' in value ? value.choice : spec.kind.default;
}

/** Whether a setting applies: it has no condition, or its condition's choice holds. */
export function applies(
    spec: SettingSpec,
    specs: SettingSpec[],
    given: Given | undefined
): boolean {
    if (!spec.when) return true;
    const condition = spec.when;
    const on = specs.find((other) => other.key === condition.key);
    const choice = on && chosen(on, given);
    return choice !== undefined && condition.values.includes(choice);
}

/** The settings in their groups, in the solver's order; ungrouped ones under "Settings". */
export function grouped(specs: SettingSpec[]): { title: string; specs: SettingSpec[] }[] {
    const groups: { title: string; specs: SettingSpec[] }[] = [];
    for (const spec of specs) {
        const title = spec.group ?? 'Settings';
        let group = groups.find((entry) => entry.title === title);
        if (!group) groups.push((group = { title, specs: [] }));
        group.specs.push(spec);
    }
    return groups;
}

/** What a value must be, if it is not: "must be above 0". Values are in project units. */
export function checkValue(spec: SettingSpec, value: ExpressionValue, units: Units): string | null {
    if (value.kind !== 'value') return null;
    const written = value.value;
    if (spec.kind.type === 'integer') {
        if (!Number.isInteger(written)) return 'must be a whole number';
        if (spec.kind.min != null && written < spec.kind.min)
            return `must be at least ${spec.kind.min}`;
        if (spec.kind.max != null && written > spec.kind.max)
            return `must be at most ${spec.kind.max}`;
        return null;
    }
    if (spec.kind.type !== 'number') return null;
    const scale = projectUnit(spec.kind.quantity, units).scale;
    const si = written * scale;
    const { min, max } = spec.kind;
    if (min && !(si > min.value || (min.inclusive && si === min.value))) {
        return `must be ${min.inclusive ? 'at least' : 'above'} ${formatNumber(min.value / scale)}`;
    }
    if (max && !(si < max.value || (max.inclusive && si === max.value))) {
        return `must be ${max.inclusive ? 'at most' : 'below'} ${formatNumber(max.value / scale)}`;
    }
    return null;
}

/**
 * The settings to keep when a setup moves to `solver`: those it also takes
 * with a value of the right kind. The rest take the new solver's defaults.
 */
export function carryOver(given: Given | undefined, solver: SolverInfo | undefined): Given {
    if (!given || !solver) return {};
    const kept: Given = {};
    for (const spec of solver.settings) {
        const value = given[spec.key];
        if (value === undefined) continue;
        const isChoice = typeof value === 'object' && 'choice' in value;
        if (spec.kind.type === 'choice') {
            const options = spec.kind.options;
            if (isChoice && options.some((option) => option.value === value.choice)) {
                kept[spec.key] = value;
            }
        } else if (!isChoice) {
            kept[spec.key] = value;
        }
    }
    return kept;
}

/** A one-line description of what values a setting takes, in SI units. */
export function describeKind(spec: SettingSpec): string {
    const kind = spec.kind;
    switch (kind.type) {
        case 'choice':
            return kind.options.map((option) => option.value).join(' | ');
        case 'integer': {
            const range = [
                kind.min != null ? `≥ ${kind.min}` : null,
                kind.max != null ? `≤ ${kind.max}` : null
            ].filter(Boolean);
            return ['whole number', ...range].join(', ');
        }
        case 'number': {
            const unit = kind.unit ?? siUnits[kind.quantity];
            const bound = (sign: string, limit: { value: number; inclusive: boolean }) =>
                `${sign}${limit.inclusive ? '=' : ''} ${formatNumber(limit.value)}`;
            const range = [
                kind.min ? bound('>', kind.min) : null,
                kind.max ? bound('<', kind.max) : null
            ].filter(Boolean);
            return (
                [kind.quantity.replace('_', ' '), ...range].join(', ') + (unit ? ` (${unit})` : '')
            );
        }
    }
}

/** A default in SI units, for the solver list. */
export function describeSiDefault(spec: SettingSpec): string {
    const kind = spec.kind;
    if (kind.type === 'number') {
        const unit = kind.unit ?? siUnits[kind.quantity];
        return `${formatNumber(kind.default)}${unit ? ` ${unit}` : ''}`;
    }
    return String(kind.default);
}
