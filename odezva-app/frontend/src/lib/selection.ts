import { goto } from '$app/navigation';
import { page } from '$app/state';

/** The selected entity of a section: `?id=` in its URL. */
export function selectedId(): number | null {
    const raw = page.url.searchParams.get('id');
    const id = raw == null ? NaN : Number(raw);
    return Number.isInteger(id) ? id : null;
}

/** Selects an entity of a section, opening the section. */
export function select(projectId: string, section: string, id: number | null) {
    const url = `/projects/${projectId}/${section}${id == null ? '' : `?id=${id}`}`;
    const same = page.url.pathname === `/projects/${projectId}/${section}`;
    return goto(url, { replaceState: same, keepFocus: true, noScroll: true });
}
