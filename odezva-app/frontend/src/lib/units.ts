import type {
    CapacitanceUnit,
    FrequencyUnit,
    InductanceUnit,
    LengthUnit,
    TimeUnit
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
