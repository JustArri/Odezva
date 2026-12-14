import { error } from '@sveltejs/kit';
import { isSection, sections } from '$lib/sections';

export function load({ params }) {
    if (!isSection(params.section)) error(404, 'No such section');
    return { section: sections.find((section) => section.id === params.section)! };
}
