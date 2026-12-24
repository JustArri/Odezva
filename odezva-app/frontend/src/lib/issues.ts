import type { IssueTarget, ProjectDetails } from '$lib/generated/editor/models';
import type { SectionId } from '$lib/sections';

/** Where an issue's target is edited: its section, and the query that selects it. */
export function issueHref(target: IssueTarget): string {
    const load = { element: 'elements', excitation: 'excitations', output: 'outputs' } as Record<
        string,
        string
    >;
    if ('id' in target && target.kind in load)
        return `geometry?load=${load[target.kind]}/${target.id}`;
    return `${sectionOf(target)}${'id' in target ? `?id=${target.id}` : ''}`;
}

/** The section that edits an issue's target. */
function sectionOf(target: IssueTarget): SectionId {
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
        case 'excitation':
        case 'output':
            return 'geometry';
        case 'signal':
            return 'signals';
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
