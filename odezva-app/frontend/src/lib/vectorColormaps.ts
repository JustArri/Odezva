/** Colors of a whole vector field from its three components, for field maps showing E⃗. */
type Rgb = [number, number, number];

export const vectorColormaps = {
    direction: {
        name: 'Direction × strength',
        about: 'Hue: direction in x–y. Lighter: toward +z, darker: toward −z. Weak fields fade out.'
    },
    direction_only: {
        name: 'Direction only',
        about: 'Hue: direction in x–y. Lighter: toward +z, darker: toward −z. Strength not shown.'
    },
    rgb: {
        name: 'RGB = x, y, z',
        about: 'Red, green and blue from x, y and z, signed: gray is zero, full ± at the top.'
    },
    rgb_abs: {
        name: 'RGB = |x|, |y|, |z|',
        about: 'Red, green and blue from the size of x, y and z: black is zero.'
    }
} satisfies Record<string, { name: string; about: string }>;

export type VectorColormapId = keyof typeof vectorColormaps;

export const DEFAULT_VECTOR_COLORMAP: VectorColormapId = 'direction';

export function isVectorColormap(value: unknown): value is VectorColormapId {
    return typeof value === 'string' && Object.hasOwn(vectorColormaps, value);
}

const clamp = (t: number) => Math.min(Math.max(Number.isFinite(t) ? t : 0, 0), 1);

/** HSL to RGB, hue in turns, all 0–1. */
function hsl(h: number, s: number, l: number): Rgb {
    const a = s * Math.min(l, 1 - l);
    const f = (n: number) => {
        const k = (n + h * 12) % 12;
        return l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
    };
    return [f(0), f(8), f(4)].map((v) => Math.round(255 * v)) as Rgb;
}

/** The color of the vector (`x`, `y`, `z`) whose strength `top` takes full color; weak
 * fields fade toward the theme's surface, dark or light. */
export function vectorColor(
    x: number,
    y: number,
    z: number,
    top: number,
    id: VectorColormapId,
    dark: boolean
): Rgb {
    const scale = top > 0 ? top : 1;
    if (id === 'rgb')
        return [x, y, z].map((c) => Math.round(255 * clamp(0.5 + c / (2 * scale)))) as Rgb;
    if (id === 'rgb_abs')
        return [x, y, z].map((c) => Math.round(255 * clamp(Math.abs(c) / scale))) as Rgb;
    const length = Math.hypot(x, y, z);
    if (!(length > 0)) return dark ? [20, 27, 34] : [245, 245, 245];
    const hue = (Math.atan2(y, x) / (2 * Math.PI) + 1) % 1;
    const color = hsl(hue, 1, 0.5 + 0.5 * (z / length) * 0.9);
    if (id === 'direction_only') return color;
    const strength = clamp(length / scale);
    const surface: Rgb = dark ? [20, 27, 34] : [245, 245, 245];
    return color.map((c, i) => Math.round(surface[i] + (c - surface[i]) * strength)) as Rgb;
}
