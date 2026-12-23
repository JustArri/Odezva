// The license Odezva is made under, as the project editor gives it, and
// whether this browser has acknowledged it.
import { license as fetchLicense } from '$lib/generated/editor/api';
import type { LicenseInfo } from '$lib/generated/editor/models';
import { editor } from '$lib/state/connection.svelte';

const KEY = 'odezva.license.acknowledged';

const state = $state({ info: null as LicenseInfo | null, acknowledged: null as string | null });

if (typeof localStorage !== 'undefined') state.acknowledged = localStorage.getItem(KEY);

let loading = false;

/** Loads the license once the editor is reachable. */
async function load() {
    if (loading || state.info) return;
    loading = true;
    try {
        const response = await fetchLicense();
        if (response.status === 200) state.info = response.data;
    } catch {
        // Tried again when the editor comes back.
    } finally {
        loading = false;
    }
}

editor.onResync(() => void load());

/** The license, once loaded. */
export const licenseInfo = () => state.info;

/** Whether this browser has acknowledged the license as it is now. */
export const licenseAcknowledged = () =>
    state.info != null && state.acknowledged === state.info.spdx;

/** Records that this browser has seen the license's terms. */
export function acknowledgeLicense() {
    if (!state.info) return;
    state.acknowledged = state.info.spdx;
    localStorage.setItem(KEY, state.info.spdx);
}
