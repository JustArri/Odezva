import type { Disabled, ProjectDetails, SolverSetupString } from '$lib/generated/editor/models';
import { isInside } from '$lib/tree';
import { tagOver } from '$lib/tags';

/** The lists of a setup's `disabled`, as the API names them. */
export type LeftOutKind = 'geometry' | 'elements' | 'excitations' | 'outputs';

const KINDS: [LeftOutKind, string, string][] = [
    ['geometry', 'geometry node', 'geometry nodes'],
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
    return tidy({ ...disabled, [kind]: list.length ? list : undefined });
}

/** `disabled` with geometry tag `tag` added or removed, the tags sorted. */
export function withTagLeftOut(
    disabled: Disabled | undefined,
    tag: string,
    on: boolean
): Disabled | undefined {
    const current = disabled?.tags ?? [];
    const tags = on
        ? [...new Set([...current, tag])].sort()
        : current.filter((entry) => entry !== tag);
    return tidy({ ...disabled, tags });
}

/** Without empty lists; `undefined` when nothing is left out. */
function tidy(disabled: Disabled): Disabled | undefined {
    for (const key of [...KINDS.map(([key]) => key), 'tags'] as const) {
        if (!disabled[key]?.length) delete disabled[key];
    }
    return Object.keys(disabled).length ? disabled : undefined;
}

/** The tag a setup leaves node `id` out with, through it or a node it is in. */
export const leftOutByTag = (
    details: ProjectDetails,
    disabled: Disabled | undefined,
    id: number
): string | null => tagOver(details, id, disabled?.tags ?? []);

/**
 * Why a setup leaves a load out without listing it: a tag of its own, or
 * the node it sits in.
 */
export function loadLeftOutBy(
    details: ProjectDetails,
    disabled: Disabled | undefined,
    load: { parent?: unknown; tags?: string[]; enabled?: boolean }
): string | null {
    const own = (load.tags ?? []).find((tag) => disabled?.tags?.includes(tag));
    if (own) return `with ${own}`;
    if (typeof load.parent === 'number') {
        const node = load.parent;
        if (
            (disabled?.geometry ?? []).includes(node) ||
            leftOutByGroup(
                details,
                disabled,
                details.geometry.find((n) => n.id === node)?.parent
            ) ||
            leftOutByTag(details, disabled, node) != null
        )
            return 'with its node';
    }
    return load.enabled === false ? 'disabled in the project' : null;
}

/** Whether a node is left out with a group or boolean the setup lists. */
export function leftOutByGroup(
    details: ProjectDetails,
    disabled: Disabled | undefined,
    parent: number | null | undefined
): boolean {
    return (disabled?.geometry ?? []).some((holder) => isInside(details, parent, holder));
}

/** "2 objects, 1 output": what a setup leaves out, as listed. */
export function leftOutSummary(disabled: Disabled | undefined): string {
    const tags = disabled?.tags?.length ?? 0;
    return KINDS.flatMap(([key, one, many]) => {
        const count = disabled?.[key]?.length ?? 0;
        return count ? [`${count} ${count === 1 ? one : many}`] : [];
    })
        .concat(tags ? [`${tags} ${tags === 1 ? 'tag' : 'tags'}`] : [])
        .join(', ');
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

/** Names of the setups that leave out node `id`, directly or with what holds it. */
export function setupsLeavingOut(
    details: ProjectDetails,
    id: number,
    parent: number | null | undefined
): string[] {
    return details.setups
        .filter(
            (entry) =>
                isLeftOut(entry.setup.disabled, 'geometry', id) ||
                leftOutByGroup(details, entry.setup.disabled, parent) ||
                leftOutByTag(details, entry.setup.disabled, id) != null
        )
        .map((entry) => entry.name);
}
