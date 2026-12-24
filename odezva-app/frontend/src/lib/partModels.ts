import type { ElementInfo, PartModelInfo } from '$lib/generated/editor/models';

/** How an element runs, as to part models. */
export type ModelState =
    | { kind: 'measured'; model: PartModelInfo }
    | { kind: 'unusable'; model: PartModelInfo }
    | { kind: 'missing'; number: string }
    | { kind: 'none' };

/** Whether `element` runs as its part model, and why not. */
export function modelState(element: ElementInfo, models: PartModelInfo[]): ModelState {
    const number = element.model;
    if (!number) return { kind: 'none' };
    const model = models.find((model) => model.part_number === number);
    if (!model) return { kind: 'missing', number };
    return model.measured ? { kind: 'measured', model } : { kind: 'unusable', model };
}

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

/** The Touchstone files a part model may come from. */
export const partModelFiles = '.s1p,.s2p,.y1p,.y2p,.z1p,.z2p,.ts,.txt';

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
