import { toSource } from '$lib/source';
import type {
    DispersionTermExprInfo,
    ColorInput,
    ColorScale,
    DispersionTermString,
    ExprInfo,
    MaterialColorExprInfo,
    MaterialInfo,
    MaterialKindExprInfo,
    MaterialKindString,
    Rgba
} from '$lib/generated/editor/models';

export type TermType = DispersionTermString['type'];

/** A material's kind as expression sources, for a patch. */
export function kindSource(kind: MaterialKindExprInfo): MaterialKindString {
    return toSource(kind) as MaterialKindString;
}

export function termSource(term: DispersionTermExprInfo): DispersionTermString {
    return toSource(term) as DispersionTermString;
}

/** A new term with typical values in GHz/ns-style projects. */
export function newTerm(type: TermType): DispersionTermString {
    switch (type) {
        case 'debye':
            return { type, delta: '1', relaxation_time: '0.01' };
        case 'lorentz':
            return { type, delta: '1', resonance_frequency: '10', damping: '1' };
        case 'drude':
            return { type, plasma_frequency: '100', collision_frequency: '1' };
    }
}

/** A term's fields: key, label and which project unit it is in. */
export const termFields: Record<
    TermType,
    { key: string; label: string; unit: 'time' | 'frequency' | null }[]
> = {
    debye: [
        { key: 'delta', label: 'Δε', unit: null },
        { key: 'relaxation_time', label: 'Relaxation time τ', unit: 'time' }
    ],
    lorentz: [
        { key: 'delta', label: 'Δε', unit: null },
        { key: 'resonance_frequency', label: 'Resonance f₀', unit: 'frequency' },
        { key: 'damping', label: 'Damping γ', unit: 'frequency' }
    ],
    drude: [
        { key: 'plasma_frequency', label: 'Plasma fₚ', unit: 'frequency' },
        { key: 'collision_frequency', label: 'Collision γ', unit: 'frequency' }
    ]
};

export const termNames: Record<TermType, string> = {
    debye: 'Debye',
    lorentz: 'Lorentz',
    drude: 'Drude'
};

type ColorType = MaterialColorExprInfo['type'];

/** Each color model's channels, in order, with labels and units. */
export const colorChannels: Record<ColorType, { key: string; label: string; unit: string }[]> = {
    rgb: [
        { key: 'r', label: 'Red', unit: '' },
        { key: 'g', label: 'Green', unit: '' },
        { key: 'b', label: 'Blue', unit: '' },
        { key: 'a', label: 'Opacity', unit: '' }
    ],
    hsv: [
        { key: 'h', label: 'Hue', unit: '°' },
        { key: 's', label: 'Saturation', unit: '' },
        { key: 'v', label: 'Value', unit: '' },
        { key: 'a', label: 'Opacity', unit: '' }
    ],
    hsl: [
        { key: 'h', label: 'Hue', unit: '°' },
        { key: 's', label: 'Saturation', unit: '' },
        { key: 'l', label: 'Lightness', unit: '' },
        { key: 'a', label: 'Opacity', unit: '' }
    ],
    scale: [
        { key: 'value', label: 'Value along the scale', unit: '' },
        { key: 'a', label: 'Opacity', unit: '' }
    ]
};

export const colorTypeNames: Record<ColorType, string> = {
    rgb: 'RGB',
    hsv: 'HSV',
    hsl: 'HSL',
    scale: 'Color scale'
};

export const colorScaleNames: Record<ColorScale, string> = {
    viridis: 'Viridis',
    magma: 'Magma',
    cool_warm: 'Cool–warm',
    gray: 'Gray'
};

/** A color channel of any model, by key. */
export function colorChannel(color: MaterialColorExprInfo, key: string): ExprInfo {
    return (color as unknown as Record<string, ExprInfo>)[key];
}

/** Whether any channel depends on `$t`, `$x`, `$y` or `$z`. */
export function colorVaries(color: MaterialColorExprInfo): boolean {
    return colorChannels[color.type].some(
        ({ key }) => colorChannel(color, key).value.kind === 'varying'
    );
}

/** The material's fill: its preview color, varying channels at their preview values. */
export function cssColor(material: { rgba: Rgba } | undefined, alpha = 1): string {
    if (!material) return 'transparent';
    const { r, g, b, a } = material.rgba;
    return `rgb(${r} ${g} ${b} / ${(a / 255) * alpha})`;
}

export function hexColor(material: { rgba: Rgba }): string {
    const { r, g, b } = material.rgba;
    return '#' + [r, g, b].map((c) => c.toString(16).padStart(2, '0')).join('');
}

/** A channel from 0 to 1, as the shortest source that keeps its byte. */
function channelSource(byte: number): string {
    return String(Number((byte / 255).toFixed(3)));
}

/** A constant RGB color from `#rrggbb`, with `alpha` as its opacity source. */
export function parseHex(hex: string, alpha = '1'): ColorInput {
    const value = parseInt(hex.slice(1), 16);
    return {
        type: 'rgb',
        r: channelSource((value >> 16) & 255),
        g: channelSource((value >> 8) & 255),
        b: channelSource(value & 255),
        a: alpha
    };
}

/**
 * A constant color of another model that looks like `preview`, to start
 * from when switching models; the opacity keeps its source.
 */
export function convertColor(type: ColorType, rgba: Rgba, alpha: string): ColorInput {
    const [r, g, b] = [rgba.r, rgba.g, rgba.b].map((c) => c / 255);
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    const chroma = max - min;
    let hue = 0;
    if (chroma > 0) {
        if (max === r) hue = ((g - b) / chroma) % 6;
        else if (max === g) hue = (b - r) / chroma + 2;
        else hue = (r - g) / chroma + 4;
    }
    const round = (value: number, digits = 3) => String(Number(value.toFixed(digits)));
    const h = round((hue * 60 + 360) % 360, 1);
    switch (type) {
        case 'rgb':
            return { ...parseHex(hexColor({ rgba })), a: alpha };
        case 'hsv':
            return { type, h, s: round(max ? chroma / max : 0), v: round(max), a: alpha };
        case 'hsl': {
            const l = (max + min) / 2;
            const s = chroma ? chroma / (1 - Math.abs(2 * l - 1)) : 0;
            return { type, h, s: round(s), l: round(l), a: alpha };
        }
        case 'scale':
            return { type, value: '0.5', scale: 'viridis', a: alpha };
    }
}

const palette = [
    '#4e79a7',
    '#f28e2b',
    '#59a14f',
    '#e15759',
    '#b07aa1',
    '#76b7b2',
    '#edc948',
    '#9c755f'
];

/** A color for the `index`-th new material. */
export function paletteColor(index: number): ColorInput {
    return parseHex(palette[index % palette.length]);
}

/** “PEC”, “εr 4.4, σ 0.02 S/m, 1 Debye”, … */
export function summarize(material: MaterialInfo): string {
    const kind = material.kind;
    if (kind.type === 'pec') return 'PEC';
    if (kind.type === 'lossy_metal') {
        const parts = [`lossy metal, σ ${kind.sigma.expression}`];
        if (kind.mu_r.expression.trim() !== '1') parts.push(`μr ${kind.mu_r.expression}`);
        return parts.join(' · ');
    }
    const value = (field: { expression: string }) => field.expression;
    const parts = [kind.dispersion_table ? 'εr table' : `εr ${value(kind.epsilon_r)}`];
    if (kind.magnetic_dispersion_table) parts.push('μr table');
    else if (kind.mu_r.expression.trim() !== '1') parts.push(`μr ${value(kind.mu_r)}`);
    if (kind.sigma.expression.trim() !== '0') parts.push(`σ ${value(kind.sigma)}`);
    if (kind.sigma_m.expression.trim() !== '0') parts.push(`σm ${value(kind.sigma_m)}`);
    const terms = [...(kind.electric_dispersion ?? []), ...(kind.magnetic_dispersion ?? [])];
    if (kind.loss_tangent) parts.push(`tan δ ${value(kind.loss_tangent.tan_delta)}`);
    if (kind.magnetic_loss_tangent)
        parts.push(`tan δμ ${value(kind.magnetic_loss_tangent.tan_delta)}`);
    if (terms.length)
        parts.push(`${terms.length} dispersion ${terms.length === 1 ? 'term' : 'terms'}`);
    if (kind.nonlinear) parts.push('nonlinear');
    if (kind.ferrite) parts.push('ferrite');
    const anisotropy = kind.anisotropy;
    if (
        anisotropy &&
        [anisotropy.x, anisotropy.y, anisotropy.z].some(
            (axis) => axis && Object.values(axis).some(Boolean)
        )
    )
        parts.push('anisotropic');
    return parts.join(' · ');
}

/** A name not yet used: `base 1`, `base 2`, … */
export function freshName(base: string, taken: { name: string }[]): string {
    const names = new Set(taken.map((entry) => entry.name));
    for (let n = 1; ; n += 1) {
        const name = `${base} ${n}`;
        if (!names.has(name)) return name;
    }
}
