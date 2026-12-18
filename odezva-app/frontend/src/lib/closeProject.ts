import { goto } from '$app/navigation';
import { page } from '$app/state';
import * as api from '$lib/generated/editor/api';
import { ask } from '$lib/state/dialog.svelte';
import { openProjects } from '$lib/state/projects.svelte';

/**
 * Closes a project, asking first whether to save edits made since the last save. Resolves
 * false when the user changed their mind. Leaving its page, it goes to the next open project,
 * or to the project list.
 */
export async function closeProject(id: string, name: string, unsaved: boolean): Promise<boolean> {
    let save = false;
    if (unsaved) {
        const answer = await ask(
            `Close ‘${name}’?`,
            'Edits since the last save are lost unless you save first.',
            [
                { label: 'Close without saving', value: 'discard', tone: 'danger' },
                { label: 'Save and close', value: 'save', tone: 'primary' }
            ]
        );
        if (!answer) return false;
        save = answer === 'save';
    }
    const open = openProjects();
    const at = open.findIndex((project) => project.id === id);
    const next = open[at + 1] ?? open[at - 1];
    if (save) await api.saveProject(id);
    await api.closeProject(id);
    if (page.params.id === id) await goto(next && next.id !== id ? `/projects/${next.id}` : '/');
    return true;
}
