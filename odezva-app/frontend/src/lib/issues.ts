import type { IssueTarget, ProjectDetails } from '$lib/generated/editor/models';
import type { SectionId } from '$lib/sections';

/** The section that edits an issue's target. */
export function sectionOf(target: IssueTarget): SectionId {
    switch (target.kind) {
        case 'frequencies_of_interest':
            return 'project';
        case 'domain':
            return 'domain';
        case 'material':
            return 'materials';
        case 'node':
            return 'geometry';
        case 'element':
            return 'elements';
        case 'signal':
            return 'signals';
        case 'excitation':
            return 'excitations';
        case 'output':
            return 'outputs';
        case 'setup':
            return 'setups';
    }
}

/** “material ‘glass’”, “frequencies of interest”, … */
export function describeTarget(target: IssueTarget, details: ProjectDetails | null): string {
    if (target.kind === 'frequencies_of_interest') return 'frequencies of interest';
    if (target.kind === 'domain') return 'domain';
    const list = {
        material: details?.materials,
        node: details?.geometry,
        element: details?.elements,
        signal: details?.signals,
        excitation: details?.excitations,
        output: details?.outputs,
        setup: details?.setups
    }[target.kind] as { id: number; name: string }[] | undefined;
    const found = list?.find((entry) => entry.id === target.id);
    const noun =
        target.kind === 'node' ? ((found as { kind?: string })?.kind ?? 'node') : target.kind;
    const name = target.kind === 'node' ? (found as { path?: string })?.path : found?.name;
    return name ? `${noun} ‘${name}’` : `${noun} ${target.id}`;
}
