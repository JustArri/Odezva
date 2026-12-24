import { goto } from '$app/navigation';
import { page } from '$app/state';

function param(name: string): number | null {
    const raw = page.url.searchParams.get(name);
    const id = raw == null ? NaN : Number(raw);
    return Number.isInteger(id) ? id : null;
}

/** The selected entity of a section: `?id=` in its URL. */
export const selectedId = () => param('id');

/** The selected group of the geometry: `?group=` in its URL. */
export const selectedGroup = () => param('group');

function open(projectId: string, section: string, query: string) {
    const url = `/projects/${projectId}/${section}${query}`;
    const same = page.url.pathname === `/projects/${projectId}/${section}`;
    return goto(url, { replaceState: same, keepFocus: true, noScroll: true });
}

/**
 * Selects an entity of a section, opening the section; an element,
 * excitation or output is selected in the geometry tree.
 */
export function select(projectId: string, section: string, id: number | null) {
    if (isLoadSection(section))
        return id == null ? open(projectId, 'geometry', '') : selectLoad(projectId, section, id);
    return open(projectId, section, id == null ? '' : `?id=${id}`);
}

const isLoadSection = (section: string): section is LoadSection =>
    section === 'elements' || section === 'excitations' || section === 'outputs';

/** Selects a group of the geometry, opening the section. */
export function selectGroup(projectId: string, id: number) {
    return open(projectId, 'geometry', `?group=${id}`);
}

/** A section of loads: what sits on a geometry node. */
export type LoadSection = 'elements' | 'excitations' | 'outputs';

/** The load selected in the geometry tree: `?load=elements/3` in its URL. */
export function selectedLoad(): { section: LoadSection; id: number } | null {
    const match = /^(elements|excitations|outputs)\/(\d+)$/.exec(
        page.url.searchParams.get('load') ?? ''
    );
    return match ? { section: match[1] as LoadSection, id: Number(match[2]) } : null;
}

/** Selects a load in the geometry tree, its form beside it, staying in the geometry. */
export function selectLoad(projectId: string, section: LoadSection, id: number) {
    return open(projectId, 'geometry', `?load=${section}/${id}`);
}

/** The load the views show as selected: the one picked in the geometry tree. */
export function viewedLoad(section: string | undefined): { section?: string; id: number | null } {
    return (section === 'geometry' ? selectedLoad() : null) ?? { id: null };
}
