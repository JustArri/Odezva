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

/** Selects an entity of a section, opening the section. */
export function select(projectId: string, section: string, id: number | null) {
    return open(projectId, section, id == null ? '' : `?id=${id}`);
}

/** Selects a group of the geometry, opening the section. */
export function selectGroup(projectId: string, id: number) {
    return open(projectId, 'geometry', `?group=${id}`);
}
