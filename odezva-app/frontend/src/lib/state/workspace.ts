import { getContext, setContext, type Snippet } from 'svelte';
import { ui } from '$lib/state/ui.svelte';

const KEY = Symbol('workspace');

/**
 * The canvas of a 2D project, which section editors put between their list
 * and their form; `null` where a section shows none.
 */
export function provideWorkspace(canvas: () => Snippet | null) {
    setContext(KEY, canvas);
}

export function workspaceCanvas(): () => Snippet | null {
    return getContext<(() => Snippet | null) | undefined>(KEY) ?? (() => null);
}

/** The classes of an editor's form: beside a canvas, a panel of the width
 * `formWidth` gives. */
export function formPane(canvas: Snippet | null): string {
    return canvas ? 'border-line shrink-0 overflow-auto border-l' : 'min-w-0 flex-1 overflow-auto';
}

/** The width of an editor's form beside a canvas, as dragged. */
export function formWidth(canvas: Snippet | null): string | undefined {
    return canvas ? `${ui.formWidth}px` : undefined;
}
