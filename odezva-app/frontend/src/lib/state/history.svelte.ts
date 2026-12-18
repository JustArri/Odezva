/**
 * Undo and redo, kept in the GUI per open project. Each step knows how to
 * undo and redo itself through the editor's API; the editor keeps no history.
 */

export type Step = {
    label: string;
    undo: () => Promise<unknown>;
    redo: () => Promise<unknown>;
};

const LIMIT = 100;

class ProjectHistory {
    past = $state<Step[]>([]);
    future = $state<Step[]>([]);
    busy = $state(false);

    /** Ids of entities recreated by undo or redo, by the id steps know them by. */
    ids = new Map<string, number>();

    /** Steps of the group being recorded, which become one step. */
    group: Step[] | null = null;
}

const histories = new Map<string, ProjectHistory>();

export function projectHistory(project: string): ProjectHistory {
    let history = histories.get(project);
    if (!history) {
        history = new ProjectHistory();
        histories.set(project, history);
    }
    return history;
}

export function forgetHistory(project: string) {
    histories.delete(project);
}

export function record(project: string, step: Step) {
    const history = projectHistory(project);
    if (history.group) {
        history.group.push(step);
        return;
    }
    history.past.push(step);
    if (history.past.length > LIMIT) history.past.shift();
    history.future = [];
}

/** Runs `work`, recording its edits as one step. */
export async function grouped<T>(project: string, label: string, work: () => Promise<T>) {
    const history = projectHistory(project);
    if (history.group) return work();
    const steps: Step[] = [];
    history.group = steps;
    try {
        return await work();
    } finally {
        history.group = null;
        if (steps.length) {
            record(project, {
                label,
                undo: async () => {
                    for (const step of [...steps].reverse()) await step.undo();
                },
                redo: async () => {
                    for (const step of steps) await step.redo();
                }
            });
        }
    }
}

async function travel(project: string, from: 'past' | 'future') {
    const history = projectHistory(project);
    const step = history[from].at(-1);
    if (!step || history.busy) return;
    history.busy = true;
    try {
        history[from].pop();
        await (from === 'past' ? step.undo() : step.redo());
        (from === 'past' ? history.future : history.past).push(step);
    } finally {
        history.busy = false;
    }
}

/** Undoes the last step. A step that fails is dropped, and the error thrown. */
export const undo = (project: string) => travel(project, 'past');

export const redo = (project: string) => travel(project, 'future');

const key = (kind: string, id: number) => `${kind}/${id}`;

/** The id an entity has now, after any recreation. */
export function resolve(project: string, kind: string, id: number): number {
    const ids = projectHistory(project).ids;
    let current = id;
    for (let next = ids.get(key(kind, current)); next !== undefined; ) {
        current = next;
        next = ids.get(key(kind, current));
    }
    return current;
}

/** Records that the entity steps know as `id` was recreated as `now`. */
export function rebind(project: string, kind: string, id: number, now: number) {
    const ids = projectHistory(project).ids;
    const current = resolve(project, kind, id);
    // The editor reuses freed ids: `now` names this entity from here on,
    // not one it once stood for.
    ids.delete(key(kind, now));
    if (current !== now) ids.set(key(kind, current), now);
}
