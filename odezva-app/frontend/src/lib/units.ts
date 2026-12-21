import type {
    CapacitanceUnit,
    ConductanceUnit,
    ConductivityUnit,
    CurrentUnit,
    ElectricFieldUnit,
    FrequencyUnit,
    InductanceUnit,
    LengthUnit,
    MagneticConductivityUnit,
    ResistanceUnit,
    TimeUnit,
    Units,
    VoltageUnit
} from '$lib/generated/editor/models';

/** Display symbols of the units, by their wire names. */
export const lengthUnits: Record<LengthUnit, string> = {
    m: 'm',
    cm: 'cm',
    mm: 'mm',
    um: 'µm',
    nm: 'nm'
};

export const frequencyUnits: Record<FrequencyUnit, string> = {
    Hz: 'Hz',
    kHz: 'kHz',
    MHz: 'MHz',
    GHz: 'GHz',
    THz: 'THz'
};

export const timeUnits: Record<TimeUnit, string> = {
    s: 's',
    ms: 'ms',
    us: 'µs',
    ns: 'ns',
    ps: 'ps',
    fs: 'fs'
};

export const inductanceUnits: Record<InductanceUnit, string> = {
    H: 'H',
    mH: 'mH',
    uH: 'µH',
    nH: 'nH',
    pH: 'pH'
};

export const capacitanceUnits: Record<CapacitanceUnit, string> = {
    F: 'F',
    mF: 'mF',
    uF: 'µF',
    nF: 'nF',
    pF: 'pF',
    fF: 'fF'
};

export const resistanceUnits: Record<ResistanceUnit, string> = {
    MOhm: 'MΩ',
    kOhm: 'kΩ',
    Ohm: 'Ω',
    mOhm: 'mΩ'
};

export const voltageUnits: Record<VoltageUnit, string> = {
    kV: 'kV',
    V: 'V',
    mV: 'mV',
    uV: 'µV'
};

export const currentUnits: Record<CurrentUnit, string> = {
    A: 'A',
    mA: 'mA',
    uA: 'µA',
    nA: 'nA',
    pA: 'pA',
    fA: 'fA'
};

export const conductivityUnits: Record<ConductivityUnit, string> = {
    'MS/m': 'MS/m',
    'kS/m': 'kS/m',
    'S/m': 'S/m',
    'mS/m': 'mS/m',
    'uS/m': 'µS/m'
};

export const magneticConductivityUnits: Record<MagneticConductivityUnit, string> = {
    'MOhm/m': 'MΩ/m',
    'kOhm/m': 'kΩ/m',
    'Ohm/m': 'Ω/m',
    'mOhm/m': 'mΩ/m'
};

export const electricFieldUnits: Record<ElectricFieldUnit, string> = {
    'MV/m': 'MV/m',
    'kV/m': 'kV/m',
    'V/m': 'V/m',
    'mV/m': 'mV/m',
    'uV/m': 'µV/m'
};

export const conductanceUnits: Record<ConductanceUnit, string> = {
    kS: 'kS',
    S: 'S',
    mS: 'mS',
    uS: 'µS',
    nS: 'nS',
    pS: 'pS'
};

export const inductanceScale: Record<InductanceUnit, number> = {
    H: 1,
    mH: 1e-3,
    uH: 1e-6,
    nH: 1e-9,
    pH: 1e-12
};

export const capacitanceScale: Record<CapacitanceUnit, number> = {
    F: 1,
    mF: 1e-3,
    uF: 1e-6,
    nF: 1e-9,
    pF: 1e-12,
    fF: 1e-15
};

/** A number for display: up to 6 significant digits, no trailing zeros. */
export function formatNumber(value: number): string {
    if (!Number.isFinite(value)) return String(value);
    const magnitude = Math.abs(value);
    if (magnitude !== 0 && (magnitude >= 1e6 || magnitude < 1e-4)) {
        return value.toExponential(4).replace(/\.?0+e/, 'e');
    }
    return String(Number(value.toPrecision(6)));
}

/**
 * A parameter's value at a point, as `formatValue` shows numbers; an
 * expression as it is.
 */
export function formatPoint(value: string): string {
    const number = Number(value.trim());
    return value.trim() !== '' && Number.isFinite(number) ? formatValue(number) : value;
}

/** A point's values: `a = 10.02, b = 6.771`. */
export function pointLabel(values: { parameter: string; value: string }[]): string {
    return values.map((value) => `${value.parameter} = ${formatPoint(value.value)}`).join(', ');
}

/**
 * A computed value as results show it: `digits` significant digits, trailing zeros dropped,
 * a true minus sign, and an exponent only past 10⁵ or below 10⁻³. Values the user typed keep
 * `formatNumber`, which loses nothing.
 */
export function formatValue(value: number, digits = 4): string {
    if (!Number.isFinite(value)) return String(value);
    const magnitude = Math.abs(value);
    let text: string;
    if (magnitude !== 0 && (magnitude >= 1e5 || magnitude < 1e-3)) {
        text = value
            .toExponential(digits - 1)
            .replace(/\.?0+e/, 'e')
            .replace('e+', 'e');
    } else {
        text = String(Number(value.toPrecision(digits)));
    }
    return text.replaceAll('-', '−');
}

/** How many SI units one display unit is: `value_SI / scale` gives display. */
export const lengthScale: Record<LengthUnit, number> = {
    m: 1,
    cm: 1e-2,
    mm: 1e-3,
    um: 1e-6,
    nm: 1e-9
};

export const frequencyScale: Record<FrequencyUnit, number> = {
    Hz: 1,
    kHz: 1e3,
    MHz: 1e6,
    GHz: 1e9,
    THz: 1e12
};

export const timeScale: Record<TimeUnit, number> = {
    s: 1,
    ms: 1e-3,
    us: 1e-6,
    ns: 1e-9,
    ps: 1e-12,
    fs: 1e-15
};

export const resistanceScale: Record<ResistanceUnit, number> = {
    MOhm: 1e6,
    kOhm: 1e3,
    Ohm: 1,
    mOhm: 1e-3
};

export const voltageScale: Record<VoltageUnit, number> = { kV: 1e3, V: 1, mV: 1e-3, uV: 1e-6 };

export const currentScale: Record<CurrentUnit, number> = {
    A: 1,
    mA: 1e-3,
    uA: 1e-6,
    nA: 1e-9,
    pA: 1e-12,
    fA: 1e-15
};

export const conductivityScale: Record<ConductivityUnit, number> = {
    'MS/m': 1e6,
    'kS/m': 1e3,
    'S/m': 1,
    'mS/m': 1e-3,
    'uS/m': 1e-6
};

export const magneticConductivityScale: Record<MagneticConductivityUnit, number> = {
    'MOhm/m': 1e6,
    'kOhm/m': 1e3,
    'Ohm/m': 1,
    'mOhm/m': 1e-3
};

export const electricFieldScale: Record<ElectricFieldUnit, number> = {
    'MV/m': 1e6,
    'kV/m': 1e3,
    'V/m': 1,
    'mV/m': 1e-3,
    'uV/m': 1e-6
};

export const conductanceScale: Record<ConductanceUnit, number> = {
    kS: 1e3,
    S: 1,
    mS: 1e-3,
    uS: 1e-6,
    nS: 1e-9,
    pS: 1e-12
};

/** The project's units with every optional one filled in by its default. */
export function fullUnits(units: Units): Required<Units> {
    return {
        inductance: 'nH',
        capacitance: 'pF',
        resistance: 'Ohm',
        voltage: 'V',
        current: 'A',
        conductivity: 'S/m',
        magnetic_conductivity: 'Ohm/m',
        electric_field: 'V/m',
        conductance: 'S',
        ...Object.fromEntries(Object.entries(units).filter(([, value]) => value != null)),
        length: units.length,
        frequency: units.frequency,
        time: units.time
    } as Required<Units>;
}

/** Every unit a project chooses: its key, label, symbols and SI scales. */
export const unitKinds = [
    { key: 'length', label: 'Length', symbols: lengthUnits, scales: lengthScale },
    { key: 'frequency', label: 'Frequency', symbols: frequencyUnits, scales: frequencyScale },
    { key: 'time', label: 'Time', symbols: timeUnits, scales: timeScale },
    { key: 'inductance', label: 'Inductance', symbols: inductanceUnits, scales: inductanceScale },
    {
        key: 'capacitance',
        label: 'Capacitance',
        symbols: capacitanceUnits,
        scales: capacitanceScale
    },
    { key: 'resistance', label: 'Resistance', symbols: resistanceUnits, scales: resistanceScale },
    {
        key: 'conductance',
        label: 'Conductance',
        symbols: conductanceUnits,
        scales: conductanceScale
    },
    { key: 'voltage', label: 'Voltage', symbols: voltageUnits, scales: voltageScale },
    { key: 'current', label: 'Current', symbols: currentUnits, scales: currentScale },
    {
        key: 'conductivity',
        label: 'Conductivity',
        symbols: conductivityUnits,
        scales: conductivityScale
    },
    {
        key: 'magnetic_conductivity',
        label: 'Magnetic conductivity',
        symbols: magneticConductivityUnits,
        scales: magneticConductivityScale
    },
    {
        key: 'electric_field',
        label: 'Electric field',
        symbols: electricFieldUnits,
        scales: electricFieldScale
    }
] as const;

export type UnitKey = (typeof unitKinds)[number]['key'];

/** The symbol and SI scale of the project's unit for `key`. */
export function unitOf(units: Units, key: UnitKey): { symbol: string; scale: number } {
    const kind = unitKinds.find((entry) => entry.key === key)!;
    const unit = fullUnits(units)[key];
    return {
        symbol: (kind.symbols as Record<string, string>)[unit],
        scale: (kind.scales as Record<string, number>)[unit]
    };
}
