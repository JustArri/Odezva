import type { FrequencyUnit, LengthUnit, TimeUnit } from '$lib/generated/models';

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

/** A number for display: up to 6 significant digits, no trailing zeros. */
export function formatNumber(value: number): string {
    if (!Number.isFinite(value)) return String(value);
    const magnitude = Math.abs(value);
    if (magnitude !== 0 && (magnitude >= 1e6 || magnitude < 1e-4)) {
        return value.toExponential(4).replace(/\.?0+e/, 'e');
    }
    return String(Number(value.toPrecision(6)));
}
