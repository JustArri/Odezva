import { formatValue } from '$lib/units';

/** An impedance, Ω. */
export interface Impedance {
    re: number;
    im: number;
}

/**
 * One impedance as engineers write it: `50`, `15-133.8j`, `15 - j133.8`,
 * `-133.8j` (an `i` serves too). Null when it is not one, or its real
 * part is not above 0.
 */
export function parseImpedance(text: string): Impedance | null {
    const compact = text.replace(/\s+/g, '').replace(/Ω$/, '');
    const units = (compact.match(/[ij]/g) ?? []).length;
    let z: Impedance | null;
    if (units === 0) {
        z = compact === '' ? null : { re: Number(compact), im: 0 };
    } else if (units > 1) {
        z = null;
    } else {
        // The unit may stand before or after the imaginary part's number.
        const body = compact.replace(/[ij]/, '');
        let split = -1;
        for (let k = body.length - 1; k >= 1; k--) {
            if ((body[k] === '+' || body[k] === '-') && !/[eE]/.test(body[k - 1])) {
                split = k;
                break;
            }
        }
        const re = split < 0 ? 0 : Number(body.slice(0, split));
        const imText = split < 0 ? body : body.slice(split);
        const im = imText === '' || imText === '+' ? 1 : imText === '-' ? -1 : Number(imText);
        z = { re, im };
    }
    return z && Number.isFinite(z.re) && Number.isFinite(z.im) && z.re > 0 ? z : null;
}

/** An impedance in the form the job service reads: `50`, `15-133.8j`. */
export function impedanceQuery(z: Impedance): string {
    if (z.im === 0) return String(z.re);
    return `${z.re}${z.im < 0 ? '-' : '+'}${Math.abs(z.im)}j`;
}

/** An impedance for reading: `50`, `15 − 133.8j`. */
export function formatImpedance(z: Impedance): string {
    if (z.im === 0) return formatValue(z.re);
    return `${formatValue(z.re)} ${z.im < 0 ? '−' : '+'} ${formatValue(Math.abs(z.im))}j`;
}

export const real = (r: number): Impedance => ({ re: r, im: 0 });

export const sameImpedance = (a: Impedance, b: Impedance) => a.re === b.re && a.im === b.im;
