import type { Choice } from '$lib/components/ConfirmDialog.svelte';

type Request = {
    title: string;
    message: string;
    choices: Choice[];
    resolve: (value: string | null) => void;
};

const state = $state({ request: null as Request | null });

/** The question being asked, for the root layout to show. */
export function pendingDialog(): Request | null {
    return state.request;
}

/** Asks the user; answers the chosen value, or `null` for Cancel. */
export function ask(title: string, message: string, choices: Choice[]): Promise<string | null> {
    // Only one shows at a time: the one it replaces is cancelled.
    state.request?.resolve(null);
    return new Promise((resolve) => {
        state.request = {
            title,
            message,
            choices,
            resolve: (value) => {
                state.request = null;
                resolve(value);
            }
        };
    });
}
