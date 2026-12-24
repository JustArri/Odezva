import { DEFAULT_COLORMAPS, isColormap, type ColormapId, type ColormapKind } from '$lib/colormaps';
import {
    DEFAULT_VECTOR_COLORMAP,
    isVectorColormap,
    type VectorColormapId
} from '$lib/vectorColormaps';

/**
 * Layout choices shared across the app and remembered between visits: the
 * bottom panel's tab, whether it is open and its height, whether the section
 * menu is collapsed, the widths of the
 * panes beside the canvas, whether the
 * geometry strip is shown, the z range it shows per project, how fast
 * field series play, how many frames a period plays in, how each kind of complex chart is viewed, how the
 * structure shows over 2D field maps, their color maps, and per project the 2D grid, the
 * mesh shown and the geometry clicks pass through.
 */
type BottomTab = 'issues' | 'jobs' | 'parameters' | 'masks' | 'tables';

/** The categories the geometry tree can list or leave out. */
export type TreeFilters = {
    geometry: boolean;
    elements: boolean;
    excitations: boolean;
    outputs: boolean;
};

interface Layout {
    bottomTab: BottomTab;
    bottomOpen: boolean;
    bottomHeight: number;
    listWidth: number;
    formWidth: number;
    geometryRanges: Record<string, ViewRange>;
    playbackFps: number;
    playbackSmooth: boolean;
    phaseFrames: number;
    sampledColors: boolean;
    structure: StructureSetting;
    fieldSmooth: boolean;
    fieldDb: boolean;
    fieldDbFloor: number;
    field3d: boolean;
    fieldArrows: ArrowSetting;
    fieldIso: IsoSetting;
    fieldFog: FogSetting;
    fieldStreams: StreamSetting;
    fieldIsolines: IsolineSetting;
    fieldColormaps: Partial<Record<ColormapKind, ColormapId>>;
    fieldVectorColormap: VectorColormapId;
    complexViews: Record<string, string>;
    canvasGrids: Record<string, CanvasGrid>;
    meshViews: Record<string, MeshSetting>;
    /** Per project, the geometry nodes the views' clicks pass through. */
    clickThrough: Record<string, number[]>;
    /** Per project, the geometry nodes the views leave out. */
    hidden: Record<string, number[]>;
    /** Per project, the elements and excitations the views leave out, as `elements/3`. */
    hiddenDevices: Record<string, string[]>;
    /** What the geometry tree lists: nodes, elements, excitations, outputs. */
    treeFilters: TreeFilters;
    /** Per project, the elements and excitations the views' clicks pass through. */
    clickThroughDevices: Record<string, string[]>;
    /** Side cards folded closed, by name. */
    foldedCards: Record<string, boolean>;
    /** Whether a field view shows its panel of controls. */
    viewPanel: boolean;
    /** Whether the section menu shows icons only, and where a section has its own list beside. */
    menuCollapsed: boolean;
    menuCollapsedBeside: boolean;
}

/** Whether 3D views draw the field's direction as arrows, through the volume or on the
 * planes, about how many along the longer side, and whether their length follows the field. */
export type ArrowSetting = {
    show: boolean;
    where: 'volume' | 'planes';
    density: number;
    /** By value, on the color scale's terms (in proportion, or by level over the dB range,
     * as CST's smart scaling), or all one. */
    length: ArrowLength;
};

export type ArrowLength = 'value' | 'fixed';

/** Isosurfaces through a volume, at `level` of the color range from its bottom, 0–1; a
 * signed field has one at each sign, at `level` of its largest magnitude. */
export type IsoSetting = { show: boolean; level: number };
/** The field as fog through the volume, `density` from 1 to 100. */
const FOG_FROM_DB = 0.5;

/** The fog: how thick it is, and the share of the color range it starts from, one share on
 * a linear scale and one on a dB scale, where weak fields take much more of the range. */
export type FogSetting = { show: boolean; density: number; from: number; fromDb: number };

/** Isolines over field maps and planes, `count` levels inside the color scale. */
export type IsolineSetting = { show: boolean; count: number };

/** Field lines through a volume, at most `count`. */
export type StreamSetting = { show: boolean; count: number };

/** Whether 2D field maps draw the objects over the field, and how opaque their fill is, 0–1. */
export type StructureSetting = { show: boolean; opacity: number };

/** Whether a project's view draws a setup's mesh, and which setup's (`null`: the first). */
export type MeshSetting = { show: boolean; setup: number | null };

/** Whether each project's mesh is shown: only after asking for it, and
 * never brought back by a reload, since meshing a large model takes time. */
const meshShown = $state<Record<string, boolean>>({});

/**
 * The 2D canvas grid of a project: its spacing in project length units
 * (`null`: chosen from the zoom), how many parts minor lines divide it in
 * (1: none), whether it is drawn, and what drags with Ctrl snap to: the
 * grid, other objects, or both.
 */
export type CanvasGrid = {
    step: number | null;
    minor: number;
    show: boolean;
    snapGrid: boolean;
    snapObjects: boolean;
};

export const DEFAULT_GRID: CanvasGrid = {
    step: null,
    minor: 5,
    show: true,
    snapGrid: true,
    snapObjects: true
};

export type ViewRange = { start: number; end: number };

const KEY = 'odezva-layout';
const defaults: Layout = {
    bottomTab: 'jobs',
    bottomOpen: true,
    bottomHeight: 176,
    listWidth: 288,
    formWidth: 416,
    geometryRanges: {},
    playbackFps: 15,
    playbackSmooth: true,
    phaseFrames: 36,
    sampledColors: true,
    structure: { show: true, opacity: 0.25 },
    fieldSmooth: true,
    fieldDb: false,
    fieldDbFloor: -40,
    field3d: false,
    fieldArrows: { show: false, where: 'volume', density: 20, length: 'value' },
    fieldIso: { show: false, level: 0.5 },
    fieldFog: { show: false, density: 20, from: 0.1, fromDb: FOG_FROM_DB },
    fieldStreams: { show: false, count: 40 },
    fieldIsolines: { show: false, count: 9 },
    fieldColormaps: {},
    fieldVectorColormap: DEFAULT_VECTOR_COLORMAP,
    complexViews: {},
    canvasGrids: {},
    meshViews: {},
    clickThrough: {},
    hidden: {},
    hiddenDevices: {},
    clickThroughDevices: {},
    treeFilters: { geometry: true, elements: true, excitations: true, outputs: true },
    foldedCards: {},
    viewPanel: true,
    menuCollapsed: false,
    menuCollapsedBeside: true
};

function stored(): Layout {
    try {
        const value = JSON.parse(localStorage.getItem(KEY) ?? '{}');
        const layout = { ...defaults, ...(value && typeof value === 'object' ? value : {}) };
        if (!layout.geometryRanges || typeof layout.geometryRanges !== 'object') {
            layout.geometryRanges = {};
        }
        if (!layout.complexViews || typeof layout.complexViews !== 'object') {
            layout.complexViews = {};
        }
        if (!layout.canvasGrids || typeof layout.canvasGrids !== 'object') {
            layout.canvasGrids = {};
        }
        if (!layout.meshViews || typeof layout.meshViews !== 'object') {
            layout.meshViews = {};
        }
        if (!layout.clickThrough || typeof layout.clickThrough !== 'object') {
            layout.clickThrough = {};
        }
        if (!layout.hidden || typeof layout.hidden !== 'object') {
            layout.hidden = {};
        }
        if (!layout.hiddenDevices || typeof layout.hiddenDevices !== 'object') {
            layout.hiddenDevices = {};
        }
        if (!layout.treeFilters || typeof layout.treeFilters !== 'object') {
            layout.treeFilters = { ...defaults.treeFilters };
        }
        if (!layout.clickThroughDevices || typeof layout.clickThroughDevices !== 'object') {
            layout.clickThroughDevices = {};
        }
        if (!layout.foldedCards || typeof layout.foldedCards !== 'object') {
            layout.foldedCards = {};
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
/** The narrowest a pane beside the canvas gets, and the widest. */
export const PANE_MIN = 200;
export const PANE_MAX = 900;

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
    /** Whether the section menu shows icons only; `beside` where a section has its own list. */
    menuCollapsed(beside: boolean): boolean {
        return beside ? state.menuCollapsedBeside : state.menuCollapsed;
    },
    setMenuCollapsed(beside: boolean, collapsed: boolean) {
        if (beside) state.menuCollapsedBeside = collapsed;
        else state.menuCollapsed = collapsed;
        remember();
    },
    get bottomHeight() {
        return state.bottomHeight;
    },
    set bottomHeight(height: number) {
        state.bottomHeight = Math.max(BOTTOM_MIN, Math.round(height));
        remember();
    },
    get listWidth() {
        return state.listWidth;
    },
    set listWidth(width: number) {
        state.listWidth = Math.min(PANE_MAX, Math.max(PANE_MIN, Math.round(width)));
        remember();
    },
    get formWidth() {
        return state.formWidth;
    },
    set formWidth(width: number) {
        state.formWidth = Math.min(PANE_MAX, Math.max(PANE_MIN, Math.round(width)));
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
    /** Whether field series play blended between their frames. */
    get playbackSmooth() {
        return state.playbackSmooth ?? defaults.playbackSmooth;
    },
    set playbackSmooth(smooth: boolean) {
        state.playbackSmooth = smooth;
        remember();
    },
    /** How many frames the phase player shows a period in, 4 to 360. */
    get phaseFrames() {
        const count = Math.round(state.phaseFrames);
        return Number.isFinite(count) && count >= 4 && count <= 360 ? count : defaults.phaseFrames;
    },
    set phaseFrames(count: number) {
        state.phaseFrames = count;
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
    },
    /** How 2D field maps draw the structure over the field. */
    get structure(): StructureSetting {
        const stored: Partial<StructureSetting> = state.structure ?? {};
        const opacity = Number(stored.opacity);
        return {
            show: stored.show !== false,
            opacity: Number.isFinite(opacity) ? Math.min(Math.max(opacity, 0), 1) : 0.25
        };
    },
    set structure(setting: StructureSetting) {
        state.structure = setting;
        remember();
    },
    /** Whether 2D field maps blend between grid points rather than fill each point's cell. */
    get fieldSmooth(): boolean {
        return state.fieldSmooth !== false;
    },
    set fieldSmooth(smooth: boolean) {
        state.fieldSmooth = smooth;
        remember();
    },
    /** Whether field maps of magnitudes show in dB under the top of their range. */
    get fieldDb(): boolean {
        return state.fieldDb === true;
    },
    set fieldDb(db: boolean) {
        state.fieldDb = db;
        remember();
    },
    /** The lowest level a dB map tells apart, negative; weaker values take its color. */
    get fieldDbFloor(): number {
        const floor = state.fieldDbFloor;
        return Number.isFinite(floor) && floor < 0 && floor >= -200 ? floor : defaults.fieldDbFloor;
    },
    set fieldDbFloor(floor: number) {
        state.fieldDbFloor = floor;
        remember();
    },
    /** Whether 3D fields show in a 3D view rather than on one flat cut. */
    get field3d(): boolean {
        return state.field3d === true;
    },
    set field3d(three: boolean) {
        state.field3d = three;
        remember();
    },
    get fieldIsolines(): IsolineSetting {
        const setting = state.fieldIsolines;
        const count = setting?.count;
        return {
            show: setting?.show === true,
            count: Number.isInteger(count) && count >= 1 && count <= 40 ? count : 9
        };
    },
    set fieldIsolines(setting: IsolineSetting) {
        state.fieldIsolines = setting;
        remember();
    },
    get fieldStreams(): StreamSetting {
        const setting = state.fieldStreams;
        const count = setting?.count;
        return {
            show: setting?.show === true,
            count: Number.isInteger(count) && count >= 5 && count <= 400 ? count : 40
        };
    },
    set fieldStreams(setting: StreamSetting) {
        state.fieldStreams = setting;
        remember();
    },
    get fieldIso(): IsoSetting {
        const setting = state.fieldIso;
        const level = setting?.level;
        return {
            show: setting?.show === true,
            level: Number.isFinite(level) && level > 0 && level < 1 ? level : 0.5
        };
    },
    set fieldIso(setting: IsoSetting) {
        state.fieldIso = setting;
        remember();
    },
    get fieldFog(): FogSetting {
        const setting = state.fieldFog;
        const density = setting?.density;
        const from = setting?.from;
        const fromDb = setting?.fromDb;
        const share = (v: number | undefined, fallback: number) =>
            v !== undefined && Number.isFinite(v) && v >= 0 && v <= 0.95 ? v : fallback;
        return {
            show: setting?.show === true,
            density: Number.isFinite(density) && density >= 1 && density <= 100 ? density : 20,
            from: share(from, 0.1),
            fromDb: share(fromDb, FOG_FROM_DB)
        };
    },
    set fieldFog(setting: FogSetting) {
        state.fieldFog = setting;
        remember();
    },
    get fieldArrows(): ArrowSetting {
        const setting = state.fieldArrows;
        const density = setting?.density;
        return {
            show: setting?.show === true,
            where: setting?.where === 'planes' ? 'planes' : 'volume',
            density:
                Number.isInteger(density) && density >= 4 && density <= 64
                    ? density
                    : defaults.fieldArrows.density,
            length:
                setting?.length === 'fixed' ||
                (setting as { scaled?: boolean } | undefined)?.scaled === false
                    ? 'fixed'
                    : 'value'
        };
    },
    set fieldArrows(setting: ArrowSetting) {
        state.fieldArrows = setting;
        remember();
    },
    /** The color map of 2D field maps of a kind; signed values and magnitudes each keep their own. */
    fieldColormap(kind: ColormapKind): ColormapId {
        const id = state.fieldColormaps?.[kind];
        return isColormap(id) ? id : DEFAULT_COLORMAPS[kind];
    },
    setFieldColormap(kind: ColormapKind, id: ColormapId) {
        state.fieldColormaps = { ...state.fieldColormaps, [kind]: id };
        remember();
    },
    /** Whether a field view shows its panel of controls over it, as Blender's sidebar. */
    get viewPanel(): boolean {
        return state.viewPanel !== false;
    },
    set viewPanel(shown: boolean) {
        state.viewPanel = shown;
        remember();
    },
    /** Whether the side card `name` is open; cards start open, or closed if `closed`. */
    cardOpen(name: string, closed = false): boolean {
        return !(state.foldedCards[name] ?? closed);
    },
    setCardOpen(name: string, open: boolean) {
        state.foldedCards = { ...state.foldedCards, [name]: !open };
        remember();
    },
    /** The colors of maps of a whole vector field, which have their own. */
    get fieldVectorColormap(): VectorColormapId {
        const id = state.fieldVectorColormap;
        return isVectorColormap(id) ? id : DEFAULT_VECTOR_COLORMAP;
    },
    set fieldVectorColormap(id: VectorColormapId) {
        state.fieldVectorColormap = id;
        remember();
    },
    /** The view last chosen for a kind of complex chart, such as `spectrum`. */
    complexView(kind: string): string | null {
        return state.complexViews[kind] ?? null;
    },
    setComplexView(kind: string, view: string) {
        state.complexViews[kind] = view;
        remember();
    },
    canvasGrid(projectId: string): CanvasGrid {
        const { step, minor, show, snapGrid, snapObjects } = {
            ...DEFAULT_GRID,
            ...state.canvasGrids[projectId]
        };
        return { step, minor, show, snapGrid, snapObjects };
    },
    setCanvasGrid(projectId: string, grid: CanvasGrid) {
        const step = grid.step != null && grid.step > 0 ? grid.step : null;
        const minor = Math.min(20, Math.max(1, Math.round(grid.minor) || 1));
        state.canvasGrids[projectId] = { ...grid, step, minor };
        remember();
    },
    /** The geometry nodes clicks in a project's views pass through. */
    clickThrough(projectId: string): number[] {
        return state.clickThrough[projectId] ?? [];
    },
    toggleClickThrough(projectId: string, node: number) {
        const nodes = state.clickThrough[projectId] ?? [];
        const next = nodes.includes(node) ? nodes.filter((id) => id !== node) : [...nodes, node];
        if (next.length) state.clickThrough[projectId] = next;
        else delete state.clickThrough[projectId];
        remember();
    },
    /** The geometry nodes a project's views leave out. */
    hidden(projectId: string): number[] {
        return state.hidden[projectId] ?? [];
    },
    toggleHidden(projectId: string, node: number) {
        const nodes = state.hidden[projectId] ?? [];
        const next = nodes.includes(node) ? nodes.filter((id) => id !== node) : [...nodes, node];
        if (next.length) state.hidden[projectId] = next;
        else delete state.hidden[projectId];
        remember();
    },
    /** Hides `nodes` in the views, or shows them again. */
    setHidden(projectId: string, nodes: number[], hidden: boolean) {
        const rest = (state.hidden[projectId] ?? []).filter((id) => !nodes.includes(id));
        const next = hidden ? [...rest, ...nodes] : rest;
        if (next.length) state.hidden[projectId] = next;
        else delete state.hidden[projectId];
        remember();
    },
    /** The elements and excitations a project's views do not pick, as `elements/3`. */
    clickThroughDevices(projectId: string): string[] {
        return state.clickThroughDevices[projectId] ?? [];
    },
    toggleClickThroughDevice(projectId: string, key: string) {
        const keys = state.clickThroughDevices[projectId] ?? [];
        const next = keys.includes(key) ? keys.filter((k) => k !== key) : [...keys, key];
        if (next.length) state.clickThroughDevices[projectId] = next;
        else delete state.clickThroughDevices[projectId];
        remember();
    },
    /** The elements and excitations a project's views leave out, as `elements/3`. */
    hiddenDevices(projectId: string): string[] {
        return state.hiddenDevices[projectId] ?? [];
    },
    /** Whether the geometry tree lists a category. */
    treeShows(filter: keyof TreeFilters): boolean {
        return state.treeFilters[filter] !== false;
    },
    toggleTreeFilter(filter: keyof TreeFilters) {
        state.treeFilters = { ...state.treeFilters, [filter]: !this.treeShows(filter) };
        remember();
    },
    setHiddenDevices(projectId: string, keys: string[], hidden: boolean) {
        const rest = (state.hiddenDevices[projectId] ?? []).filter((key) => !keys.includes(key));
        const next = hidden ? [...rest, ...keys] : rest;
        if (next.length) state.hiddenDevices[projectId] = next;
        else delete state.hiddenDevices[projectId];
        remember();
    },
    toggleHiddenDevice(projectId: string, key: string) {
        const keys = state.hiddenDevices[projectId] ?? [];
        const next = keys.includes(key) ? keys.filter((k) => k !== key) : [...keys, key];
        if (next.length) state.hiddenDevices[projectId] = next;
        else delete state.hiddenDevices[projectId];
        remember();
    },
    meshSetting(projectId: string): MeshSetting {
        const stored: Partial<MeshSetting> = state.meshViews[projectId] ?? {};
        return {
            show: meshShown[projectId] === true,
            setup: typeof stored.setup === 'number' ? stored.setup : null
        };
    },
    setMeshSetting(projectId: string, setting: MeshSetting) {
        meshShown[projectId] = setting.show;
        state.meshViews[projectId] = { show: false, setup: setting.setup };
        remember();
    }
};
