import { redirect } from '@sveltejs/kit';
import { sections } from '$lib/sections';

export function load({ params }) {
    redirect(307, `/projects/${params.id}/${sections[0].id}`);
}
