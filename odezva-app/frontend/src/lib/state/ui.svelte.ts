/**
 * Layout choices shared across the app and remembered between visits: the
 * bottom panel's tab, whether it is open and its height, and whether the
 * geometry strip is shown.
 */
type BottomTab = 'issues' | 'jobs';

interface Layout {
    bottomTab: BottomTab;
    bottomOpen: boolean;
    bottomHeight: number;
    geometryOpen: boolean;
}

const KEY = 'odezva-layout';
const defaults: Layout = {
    bottomTab: 'jobs',
    bottomOpen: true,
    bottomHeight: 176,
    geometryOpen: true
};

function stored(): Layout {
    try {
        const value = JSON.parse(localStorage.getItem(KEY) ?? '{}');
        return { ...defaults, ...(value && typeof value === 'object' ? value : {}) };
    } catch {
        return { ...defaults };
    }
}

const state = $state(stored());

function remember() {
    try {
        localStorage.setItem(KEY, JSON.stringify(state));
    } catch {
        // Not remembered, still applied.
    }
}

export const BOTTOM_MIN = 96;

export const ui = {
    get bottomTab() {
        return state.bottomTab;
    },
    /** Choosing a tab also opens the panel, so actions show what they did. */
    set bottomTab(tab: BottomTab) {
        state.bottomTab = tab;
        state.bottomOpen = true;
        remember();
    },
    get bottomOpen() {
        return state.bottomOpen;
    },
    set bottomOpen(open: boolean) {
        state.bottomOpen = open;
        remember();
    },
    get bottomHeight() {
        return state.bottomHeight;
    },
    set bottomHeight(height: number) {
        state.bottomHeight = Math.max(BOTTOM_MIN, Math.round(height));
        remember();
    },
    get geometryOpen() {
        return state.geometryOpen;
    },
    set geometryOpen(open: boolean) {
        state.geometryOpen = open;
        remember();
    }
};
