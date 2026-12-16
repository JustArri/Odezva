import type { BlockParameter, Complex } from '$lib/generated/editor/models';

/** A one-port read from a Touchstone file, in SI. */
export interface OnePort {
    parameter: BlockParameter;
    /** Ω: S's reference, and what normalized Z and Y were divided by. */
    reference_impedance: number;
    /** Hz. */
    frequencies: number[];
    values: Complex[];
}

const frequencyUnits: Record<string, number> = { hz: 1, khz: 1e3, mhz: 1e6, ghz: 1e9 };

/**
 * Reads a one-port Touchstone file, version 1 (`.s1p`, `.y1p`, `.z1p`) or
 * 2.0: the option line `# <unit> <S|Y|Z> <MA|DB|RI> R <Ω>`, its defaults
 * GHz, S, MA and 50 Ω, then a frequency and a value per line. `!` starts a
 * comment. Version 1 Z and Y are normalized by R; version 2.0 gives them
 * in Ω and S. Other parameters (G, H) and more ports are refused.
 */
export function parseTouchstone(text: string): OnePort {
    let unit = 1e9;
    let parameter = 's' as BlockParameter;
    let format = 'ma';
    let reference = 50;
    let version2 = false;
    let ports = 1;
    const numbers: number[] = [];
    let seenOptions = false;
    text.split(/\r?\n/).forEach((raw, index) => {
        const line = raw.split('!')[0].trim();
        if (!line) return;
        const where = `line ${index + 1}`;
        if (line.startsWith('[')) {
            const keyword = line.toLowerCase();
            if (keyword.startsWith('[version]')) version2 = true;
            const count = /^\[number of ports\]\s+(\d+)/.exec(keyword);
            if (count) ports = Number(count[1]);
            const references = /^\[reference\]\s+(.+)/.exec(keyword);
            if (references) reference = Number(references[1].split(/\s+/)[0]);
            return;
        }
        if (line.startsWith('#')) {
            if (seenOptions) return;
            seenOptions = true;
            const words = line.slice(1).trim().toLowerCase().split(/\s+/).filter(Boolean);
            for (let k = 0; k < words.length; k++) {
                const word = words[k];
                if (word in frequencyUnits) unit = frequencyUnits[word];
                else if (word === 's' || word === 'y' || word === 'z') parameter = word;
                else if (word === 'g' || word === 'h') {
                    throw new Error(`${where}: ${word.toUpperCase()} parameters cannot be read`);
                } else if (word === 'ma' || word === 'db' || word === 'ri') format = word;
                else if (word === 'r') reference = Number(words[++k]);
                else throw new Error(`${where}: “${word}” is not a Touchstone option`);
            }
            return;
        }
        for (const word of line.split(/[\s,]+/).filter(Boolean)) {
            const value = Number(word);
            if (!Number.isFinite(value)) throw new Error(`${where}: “${word}” is not a number`);
            numbers.push(value);
        }
    });
    if (ports !== 1) throw new Error(`the file has ${ports} ports; a block has one`);
    if (!(reference > 0)) throw new Error('the reference impedance must be above 0 Ω');
    if (numbers.length % 3 !== 0) {
        throw new Error('a one-port file has a frequency and two numbers per point');
    }
    const frequencies: number[] = [];
    const values: Complex[] = [];
    for (let k = 0; k < numbers.length; k += 3) {
        const [f, a, b] = numbers.slice(k, k + 3);
        frequencies.push(f * unit);
        let value: Complex;
        if (format === 'ri') value = { re: a, im: b };
        else {
            const magnitude = format === 'db' ? 10 ** (a / 20) : a;
            const angle = (b * Math.PI) / 180;
            value = { re: magnitude * Math.cos(angle), im: magnitude * Math.sin(angle) };
        }
        // Version 1 normalizes Z and Y by the reference.
        if (!version2 && parameter === 'z')
            value = { re: value.re * reference, im: value.im * reference };
        if (!version2 && parameter === 'y')
            value = { re: value.re / reference, im: value.im / reference };
        values.push(value);
    }
    if (frequencies.length < 2) throw new Error('a block needs at least two frequencies');
    for (let k = 1; k < frequencies.length; k++) {
        if (!(frequencies[k] > frequencies[k - 1])) {
            throw new Error('the frequencies must increase');
        }
    }
    return { parameter, reference_impedance: reference, frequencies, values };
}
