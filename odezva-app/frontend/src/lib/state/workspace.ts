import { getContext, setContext, type Snippet } from 'svelte';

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

/** The classes of an editor's form: beside a canvas, a fixed-width panel. */
export function formPane(canvas: Snippet | null): string {
    return canvas
        ? 'border-line w-[26rem] shrink-0 overflow-auto border-l'
        : 'min-w-0 flex-1 overflow-auto';
}
