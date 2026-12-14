export type Theme = 'auto' | 'light' | 'dark';

const KEY = 'odezva-theme';
const themes: Theme[] = ['auto', 'light', 'dark'];

function stored(): Theme {
    try {
        const value = localStorage.getItem(KEY);
        return themes.includes(value as Theme) ? (value as Theme) : 'auto';
    } catch {
        return 'auto';
    }
}

const state = $state({ theme: stored() });
const media = matchMedia('(prefers-color-scheme: dark)');

function apply() {
    const dark = state.theme === 'dark' || (state.theme === 'auto' && media.matches);
    document.documentElement.classList.toggle('dark', dark);
}

media.addEventListener('change', apply);

export function theme(): Theme {
    return state.theme;
}

/** Steps auto → light → dark → auto, and remembers the choice. */
export function cycleTheme() {
    state.theme = themes[(themes.indexOf(state.theme) + 1) % themes.length];
    try {
        localStorage.setItem(KEY, state.theme);
    } catch {
        // Not remembered, still applied.
    }
    apply();
}
