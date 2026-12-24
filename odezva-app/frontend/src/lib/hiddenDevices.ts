import type { ProjectDetails } from '$lib/generated/editor/models';
import { ui } from '$lib/state/ui.svelte';

/**
 * The project without the elements and excitations its views leave out,
 * and with `outputs`, the outputs too (a result view keeps those it shows).
 */
export function shownDevices(details: ProjectDetails, outputs = false): ProjectDetails {
    const hidden = new Set(ui.hiddenDevices(details.id));
    if (!hidden.size) return details;
    return {
        ...details,
        elements: details.elements.filter((e) => !hidden.has(`elements/${e.id}`)),
        excitations: details.excitations.filter((e) => !hidden.has(`excitations/${e.id}`)),
        outputs: outputs
            ? details.outputs.filter((o) => !hidden.has(`outputs/${o.id}`))
            : details.outputs
    };
}
