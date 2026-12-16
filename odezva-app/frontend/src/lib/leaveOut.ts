import type { Disabled, ProjectDetails, SolverSetupString } from '$lib/generated/editor/models';
import { isInside } from '$lib/tree';

/** The lists of a setup's `disabled`, as the API names them. */
export type LeftOutKind = 'groups' | 'objects' | 'elements' | 'excitations' | 'outputs';

const KINDS: [LeftOutKind, string, string][] = [
    ['groups', 'group', 'groups'],
    ['objects', 'object', 'objects'],
    ['elements', 'element', 'elements'],
    ['excitations', 'excitation', 'excitations'],
    ['outputs', 'output', 'outputs']
];

/** Whether `id` is in the setup's `kind` list. */
export const isLeftOut = (disabled: Disabled | undefined, kind: LeftOutKind, id: number) =>
    disabled?.[kind]?.includes(id) ?? false;

/**
 * `disabled` with `id` added to or removed from its `kind` list, each list
 * sorted; `undefined` when nothing is left out, so the setup saves no list.
 */
export function withLeftOut(
    disabled: Disabled | undefined,
    kind: LeftOutKind,
    id: number,
    on: boolean
): Disabled | undefined {
    const current = disabled?.[kind] ?? [];
    const list = on
        ? [...new Set([...current, id])].sort((a, b) => a - b)
        : current.filter((entry) => entry !== id);
    const next: Disabled = { ...disabled, [kind]: list.length ? list : undefined };
    for (const [key] of KINDS) if (!next[key]?.length) delete next[key];
    return Object.keys(next).length ? next : undefined;
}

/** Whether a group or object is left out with a group the setup lists. */
export function leftOutByGroup(
    details: ProjectDetails,
    disabled: Disabled | undefined,
    parent: number | null | undefined
): boolean {
    return (disabled?.groups ?? []).some((group) => isInside(details, parent, group));
}

/** "2 objects, 1 output": what a setup leaves out, as listed. */
export function leftOutSummary(disabled: Disabled | undefined): string {
    return KINDS.flatMap(([key, one, many]) => {
        const count = disabled?.[key]?.length ?? 0;
        return count ? [`${count} ${count === 1 ? one : many}`] : [];
    }).join(', ');
}

/**
 * The setup with `excitation` left out, and no longer run or driven by it,
 * since naming a left-out excitation is a conflict.
 */
export function leavingOutExcitation(
    setup: SolverSetupString,
    excitation: number
): SolverSetupString {
    const next: SolverSetupString = {
        ...setup,
        disabled: withLeftOut(setup.disabled, 'excitations', excitation, true)
    };
    if (next.excitations) {
        next.excitations = next.excitations.filter((id) => id !== excitation);
    }
    if (next.simultaneous) {
        next.simultaneous = {
            ...next.simultaneous,
            drives: next.simultaneous.drives.filter((drive) => drive.excitation !== excitation)
        };
    }
    return next;
}

/** Names of the setups that leave out `id` of `kind`, directly or with a group. */
export function setupsLeavingOut(
    details: ProjectDetails,
    kind: 'groups' | 'objects',
    id: number,
    parent: number | null | undefined
): string[] {
    return details.setups
        .filter(
            (entry) =>
                isLeftOut(entry.setup.disabled, kind, id) ||
                leftOutByGroup(details, entry.setup.disabled, parent)
        )
        .map((entry) => entry.name);
}
