import { error, redirect } from '@sveltejs/kit';
import { isSection, sections } from '$lib/sections';

/** Elements, excitations and outputs are edited in the geometry tree. */
const loads = ['elements', 'excitations', 'outputs'];

export function load({ params, url }) {
    if (loads.includes(params.section)) {
        const id = url.searchParams.get('id');
        const query = id ? `?load=${params.section}/${id}` : '';
        redirect(307, `/projects/${params.id}/geometry${query}`);
    }
    if (!isSection(params.section)) error(404, 'No such section');
    return { section: sections.find((section) => section.id === params.section)! };
}
