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
        case 'object':
        case 'group':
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
        object: details?.geometry,
        group: details?.groups,
        element: details?.elements,
        signal: details?.signals,
        excitation: details?.excitations,
        output: details?.outputs,
        setup: details?.setups
    }[target.kind] as { id: number; name: string }[] | undefined;
    const name = list?.find((entry) => entry.id === target.id)?.name;
    return name ? `${target.kind} ‘${name}’` : `${target.kind} ${target.id}`;
}
