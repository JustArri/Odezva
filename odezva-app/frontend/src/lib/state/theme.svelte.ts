export type Theme = 'auto' | 'light' | 'dark';
export type Accent = { r: number; g: number; b: number };

const THEME_KEY = 'odezva-theme';
const ACCENT_KEY = 'odezva-accent';
const themes: Theme[] = ['auto', 'light', 'dark'];

export const themeLabels: Record<Theme, string> = { light: 'Light', dark: 'Dark', auto: 'Auto' };

export const accentPresets: { label: string; value: Accent | null }[] = [
    { label: 'Default', value: null },
    { label: 'Violet', value: { r: 166, g: 150, b: 255 } },
    { label: 'Green', value: { r: 80, g: 212, b: 160 } },
    { label: 'Orange', value: { r: 255, g: 173, b: 114 } },
    { label: 'Rose', value: { r: 255, g: 112, b: 136 } }
];

export const DEFAULT_ACCENT: Accent = { r: 92, g: 200, b: 255 };

function storedTheme(): Theme {
    try {
        const value = localStorage.getItem(THEME_KEY);
        return themes.includes(value as Theme) ? (value as Theme) : 'auto';
    } catch {
        return 'auto';
    }
}

function isAccent(value: unknown): value is Accent {
    if (!value || typeof value !== 'object') return false;
    return ['r', 'g', 'b'].every((channel) => {
        const number = Reflect.get(value, channel);
        return Number.isInteger(number) && number >= 0 && number <= 255;
    });
}

function storedAccent(): Accent | null {
    try {
        const value = JSON.parse(localStorage.getItem(ACCENT_KEY) ?? 'null');
        return isAccent(value) ? value : null;
    } catch {
        return null;
    }
}

const state = $state({ theme: storedTheme(), accent: storedAccent() });
const media = matchMedia('(prefers-color-scheme: dark)');

function remember(key: string, value: string | null) {
    try {
        if (value == null) localStorage.removeItem(key);
        else localStorage.setItem(key, value);
    } catch {
        // Not remembered, still applied.
    }
}

function luminance({ r, g, b }: Accent): number {
    const linear = (channel: number) => {
        const c = channel / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

function onLight(accent: Accent): Accent {
    const darken = (channel: number) => Math.round(channel * LIGHT_ACCENT_SHARE);
    return { r: darken(accent.r), g: darken(accent.g), b: darken(accent.b) };
}

// Kept equal to the share in app.css's `color-mix` for the light theme.
const LIGHT_ACCENT_SHARE = 0.72;

function textOn(accent: Accent): string {
    return luminance(accent) > 0.32 ? '#04121b' : '#ffffff';
}

function apply() {
    const root = document.documentElement;
    const dark = state.theme === 'dark' || (state.theme === 'auto' && media.matches);
    root.classList.toggle('dark', dark);

    const accent = state.accent;
    root.classList.toggle('custom-accent', accent != null);
    if (accent) {
        root.style.setProperty('--accent-rgb', `${accent.r} ${accent.g} ${accent.b}`);
        root.style.setProperty('--on-accent', textOn(dark ? accent : onLight(accent)));
    } else {
        root.style.removeProperty('--accent-rgb');
        root.style.removeProperty('--on-accent');
    }
}

media.addEventListener('change', apply);
apply();

export function theme(): Theme {
    return state.theme;
}

export function setTheme(next: Theme) {
    state.theme = next;
    remember(THEME_KEY, next);
    apply();
}

export function accent(): Accent | null {
    return state.accent;
}

export function setAccent(next: Accent | null) {
    state.accent = next && isAccent(next) ? { ...next } : null;
    remember(ACCENT_KEY, state.accent ? JSON.stringify(state.accent) : null);
    apply();
}

export function accentHex(value: Accent): string {
    return `#${[value.r, value.g, value.b].map((c) => c.toString(16).padStart(2, '0')).join('')}`;
}

export function setAccentHex(hex: string) {
    const value = hex.trim().replace(/^#/, '');
    if (!/^[0-9a-f]{6}$/i.test(value)) return;
    setAccent({
        r: Number.parseInt(value.slice(0, 2), 16),
        g: Number.parseInt(value.slice(2, 4), 16),
        b: Number.parseInt(value.slice(4, 6), 16)
    });
}
