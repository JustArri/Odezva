import { getContext, setContext } from 'svelte';
import type { ProjectStore } from './project.svelte';

const key = Symbol('project');

/** Makes a project's store available to the components below. */
export function provideProject(store: () => ProjectStore | null) {
    setContext(key, store);
}

/**
 * A getter of the store of the project being edited; call it where the value
 * is read, so the read stays reactive.
 */
export function projectContext(): () => ProjectStore | null {
    return getContext<(() => ProjectStore | null) | undefined>(key) ?? (() => null);
}
