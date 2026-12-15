/**
 * Layout choices shared across the app and remembered between visits: the
 * bottom panel's tab, whether it is open and its height, whether the
 * geometry strip is shown, the z range it shows per project, and how fast
 * field series play.
 */
type BottomTab = 'issues' | 'jobs' | 'parameters';

interface Layout {
    bottomTab: BottomTab;
    bottomOpen: boolean;
    bottomHeight: number;
    geometryOpen: boolean;
    geometryRanges: Record<string, ViewRange>;
    playbackFps: number;
    sampledColors: boolean;
}

export type ViewRange = { start: number; end: number };

const KEY = 'odezva-layout';
const defaults: Layout = {
    bottomTab: 'jobs',
    bottomOpen: true,
    bottomHeight: 176,
    geometryOpen: true,
    geometryRanges: {},
    playbackFps: 15,
    sampledColors: true
};

function stored(): Layout {
    try {
        const value = JSON.parse(localStorage.getItem(KEY) ?? '{}');
        const layout = { ...defaults, ...(value && typeof value === 'object' ? value : {}) };
        if (!layout.geometryRanges || typeof layout.geometryRanges !== 'object') {
            layout.geometryRanges = {};
        }
        return layout;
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
    },
    geometryRange(projectId: string): ViewRange | null {
        return state.geometryRanges[projectId] ?? null;
    },
    setGeometryRange(projectId: string, range: ViewRange | null) {
        if (range && range.end > range.start) state.geometryRanges[projectId] = { ...range };
        else delete state.geometryRanges[projectId];
        remember();
    },
    /** Frames per second of field series playback. */
    get playbackFps() {
        const fps = state.playbackFps;
        return Number.isFinite(fps) && fps > 0 ? fps : defaults.playbackFps;
    },
    set playbackFps(fps: number) {
        state.playbackFps = fps;
        remember();
    },
    /**
     * Whether views draw parametrized preview colors as sampled, varying
     * along z and in time, or each material in one color.
     */
    get sampledColors() {
        return state.sampledColors !== false;
    },
    set sampledColors(on: boolean) {
        state.sampledColors = on;
        remember();
    }
};
