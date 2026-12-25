import type { ProjectDetails } from '$lib/generated/editor/models';
import { ui } from '$lib/state/ui.svelte';
import { withoutHidden } from '$lib/hiddenLoads';

/**
 * The project without the elements and excitations its views leave out:
 * hidden or disabled ones, and those in a hidden node; and with `outputs`,
 * the outputs too (a result view keeps those it shows).
 */
export function shownDevices(details: ProjectDetails, outputs = false): ProjectDetails {
    return withoutHidden(details, ui.hiddenDevices(details.id), ui.hidden(details.id), outputs);
}
