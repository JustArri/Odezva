import { redirect } from '@sveltejs/kit';
/** A project opens on its geometry, to show what it is about at once. */
export function load({ params }) {
    redirect(307, `/projects/${params.id}/geometry`);
}
