/**
 * Touchstone files on their way into a project as a block: a result taken
 * on the results page waits here until that project's geometry page makes
 * an element of it, which then waits for its ports to be chosen.
 */

export type BlockFile = { name: string; content: string };

const forProjects = $state<Record<string, BlockFile>>({});
const forElements = $state<Record<number, BlockFile>>({});

/** Hands `file` to project `project`'s geometry page. */
export function handBlock(project: string, file: BlockFile) {
    forProjects[project] = file;
}

/** The file waiting for project `project`, taken. */
export function takeBlock(project: string): BlockFile | null {
    const file = forProjects[project] ?? null;
    delete forProjects[project];
    return file;
}

/** Keeps `file` for element `id`'s form, until it is used or dropped. */
export function holdForElement(id: number, file: BlockFile | null) {
    if (file) forElements[id] = file;
    else delete forElements[id];
}

/** The file waiting for element `id`'s form, if any. */
export const heldForElement = (id: number): BlockFile | null => forElements[id] ?? null;
