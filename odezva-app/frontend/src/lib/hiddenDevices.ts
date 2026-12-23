import type { ProjectDetails } from '$lib/generated/editor/models';
import { ui } from '$lib/state/ui.svelte';

/** The project without the elements and excitations its views leave out. */
export function shownDevices(details: ProjectDetails): ProjectDetails {
    const hidden = new Set(ui.hiddenDevices(details.id));
    if (!hidden.size) return details;
    return {
        ...details,
        elements: details.elements.filter((e) => !hidden.has(`elements/${e.id}`)),
        excitations: details.excitations.filter((e) => !hidden.has(`excitations/${e.id}`))
    };
}
