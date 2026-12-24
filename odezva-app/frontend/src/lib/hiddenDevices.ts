import type { ProjectDetails } from '$lib/generated/editor/models';
import { ui } from '$lib/state/ui.svelte';

/**
 * The project without the elements and excitations its views leave out:
 * hidden or disabled ones; and with `outputs`, the outputs too (a result
 * view keeps those it shows).
 */
export function shownDevices(details: ProjectDetails, outputs = false): ProjectDetails {
    const hidden = new Set(ui.hiddenDevices(details.id));
    const shown = (section: string) => (entry: { id: number; enabled?: boolean }) =>
        entry.enabled !== false && !hidden.has(`${section}/${entry.id}`);
    return {
        ...details,
        elements: details.elements.filter(shown('elements')),
        excitations: details.excitations.filter(shown('excitations')),
        outputs: outputs ? details.outputs.filter(shown('outputs')) : details.outputs
    };
}
