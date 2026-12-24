import type { ElementInfo, PartModelInfo } from '$lib/generated/editor/models';

/** How an element runs, as to part models. */
export type ModelState =
    /** As its maker's measured network. */
    | { kind: 'measured'; model: PartModelInfo }
    /** A diode on its maker's SPICE model. */
    | { kind: 'spice'; model: PartModelInfo }
    /** Its model can't be used, for `reason`. */
    | { kind: 'unusable'; model: PartModelInfo; reason: string }
    /** A diode on SPICE parameters of its own. */
    | { kind: 'own' }
    /** Ideal: no model, the project lacking the one it names. */
    | { kind: 'missing'; number: string }
    /** Ideal: no model named. */
    | { kind: 'none' };

/** A diode's fields a SPICE model gives. */
const spiceFields = [
    'saturation_current',
    'emission_coefficient',
    'series_resistance',
    'junction_capacitance',
    'junction_potential',
    'grading_coefficient',
    'depletion_coefficient',
    'transit_time',
    'breakdown_voltage',
    'breakdown_current'
] as const;

/** Whether `element` runs as its part model, and why not. */
export function modelState(element: ElementInfo, models: PartModelInfo[]): ModelState {
    const circuit = element.circuit;
    const diode = circuit.type === 'diode';
    const own =
        circuit.type === 'diode' && spiceFields.some((field) => circuit[field] != null)
            ? ({ kind: 'own' } as const)
            : null;
    const number = element.model;
    if (!number) return own ?? { kind: 'none' };
    const model = models.find((model) => model.part_number === number);
    if (!model) return own ?? { kind: 'missing', number };
    if (model.diode) {
        return diode
            ? { kind: 'spice', model }
            : { kind: 'unusable', model, reason: 'a SPICE diode model, and this is no diode' };
    }
    return model.measured
        ? { kind: 'measured', model }
        : { kind: 'unusable', model, reason: model.problem ?? '' };
}

/** Whether it runs on its ideal value: no model, nor a diode's own parameters. */
export const isIdeal = (state: ModelState) =>
    state.kind === 'none' || state.kind === 'missing' || state.kind === 'unusable';

/** A file's name without its extension, as a part number. */
export const fileStem = (name: string) => name.replace(/\.[^.]*$/, '').trim();

/**
 * Which of `numbers` each file is for, by its name: `GRM1555C1H100JA01.s2p`
 * is part number `GRM1555C1H100JA01`, case ignored. The files that match no
 * part number come back apart.
 */
export function matchFiles<F extends { name: string }>(
    files: F[],
    numbers: string[]
): { matched: { file: F; number: string }[]; unmatched: F[] } {
    const matched: { file: F; number: string }[] = [];
    const unmatched: F[] = [];
    for (const file of files) {
        const stem = fileStem(file.name).toLowerCase();
        const number = numbers.find((number) => number.toLowerCase() === stem);
        if (number) matched.push({ file, number });
        else unmatched.push(file);
    }
    return { matched, unmatched };
}

/** The Touchstone files and SPICE libraries a part model may come from. */
export const partModelFiles = '.s1p,.s2p,.y1p,.y2p,.z1p,.z2p,.ts,.lib,.mod,.spice,.cir,.txt';

/** Files the user picks, as text. */
export function pickModelFiles(multiple: boolean): Promise<{ name: string; content: string }[]> {
    return new Promise((resolve) => {
        const input = document.createElement('input');
        input.type = 'file';
        input.accept = partModelFiles;
        input.multiple = multiple;
        input.onchange = async () => {
            const files = [...(input.files ?? [])];
            resolve(
                await Promise.all(
                    files.map(async (file) => ({ name: file.name, content: await file.text() }))
                )
            );
        };
        input.oncancel = () => resolve([]);
        input.click();
    });
}
