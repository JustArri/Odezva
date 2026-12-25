/**
 * A project's 3D view, shared by every section that shows one, results
 * included: the camera and the view's switches, so turning or switching
 * in one section carries to the others.
 */

import type { SavedView } from '$lib/viewCamera';

/** `layout`: a drawn board's 2D layout in place of the 3D view. */
type Switches = { seeThrough: boolean; axes: boolean; layout: boolean };

const DEFAULTS: Switches = { seeThrough: false, axes: true, layout: false };

// The camera moves often and no view redraws on it, so it is no state.
const cameras = new Map<string, SavedView>();
const switches = $state<Record<string, Switches>>({});

/** Where the project's camera was left; none until one was turned, panned or zoomed. */
export function sharedCamera(projectId: string): SavedView | undefined {
    return cameras.get(projectId);
}

export function keepSharedCamera(projectId: string, camera: SavedView) {
    cameras.set(projectId, camera);
}

/** The project's view switches. */
export function viewSwitches(projectId: string): Switches {
    return switches[projectId] ?? DEFAULTS;
}

export function setViewSwitch(projectId: string, name: keyof Switches, on: boolean) {
    switches[projectId] = { ...viewSwitches(projectId), [name]: on };
}

/** Forgets the camera, which then fits what each view shows. */
export function forgetSharedCamera(projectId: string) {
    cameras.delete(projectId);
}
