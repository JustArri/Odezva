import type {
    DispersionTermExprInfo,
    DispersionTermString,
    MaterialColor,
    MaterialInfo,
    MaterialKindExprInfo,
    MaterialKindString
} from '$lib/generated/models';

export type TermType = DispersionTermString['type'];

/** A material's kind as expression sources, for a patch. */
export function kindSource(kind: MaterialKindExprInfo): MaterialKindString {
    if (kind.type === 'pec') return { type: 'pec' };
    return {
        type: 'normal',
        epsilon_r: kind.epsilon_r.expression,
        mu_r: kind.mu_r.expression,
        sigma: kind.sigma.expression,
        sigma_m: kind.sigma_m.expression,
        electric_dispersion: (kind.electric_dispersion ?? []).map(termSource),
        magnetic_dispersion: (kind.magnetic_dispersion ?? []).map(termSource)
    };
}

export function termSource(term: DispersionTermExprInfo): DispersionTermString {
    switch (term.type) {
        case 'debye':
            return {
                type: 'debye',
                delta: term.delta.expression,
                relaxation_time: term.relaxation_time.expression
            };
        case 'lorentz':
            return {
                type: 'lorentz',
                delta: term.delta.expression,
                resonance_frequency: term.resonance_frequency.expression,
                damping: term.damping.expression
            };
        case 'drude':
            return {
                type: 'drude',
                plasma_frequency: term.plasma_frequency.expression,
                collision_frequency: term.collision_frequency.expression
            };
    }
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

export function cssColor(color: MaterialColor | undefined, alpha = 1): string {
    if (!color) return 'transparent';
    const a = ((color.a ?? 255) / 255) * alpha;
    return `rgb(${color.r} ${color.g} ${color.b} / ${a})`;
}

export function hexColor(color: MaterialColor): string {
    return '#' + [color.r, color.g, color.b].map((c) => c.toString(16).padStart(2, '0')).join('');
}

export function parseHex(hex: string, alpha = 255): MaterialColor {
    const value = parseInt(hex.slice(1), 16);
    return { r: (value >> 16) & 255, g: (value >> 8) & 255, b: value & 255, a: alpha };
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

/** A colour for the `index`-th new material. */
export function paletteColor(index: number): MaterialColor {
    return parseHex(palette[index % palette.length]);
}

/** “PEC”, “εr 4.4, σ 0.02 S/m, 1 Debye”, … */
export function summarize(material: MaterialInfo): string {
    const kind = material.kind;
    if (kind.type === 'pec') return 'PEC';
    const value = (field: { expression: string }) => field.expression;
    const parts = [`εr ${value(kind.epsilon_r)}`];
    if (kind.mu_r.expression.trim() !== '1') parts.push(`μr ${value(kind.mu_r)}`);
    if (kind.sigma.expression.trim() !== '0') parts.push(`σ ${value(kind.sigma)}`);
    if (kind.sigma_m.expression.trim() !== '0') parts.push(`σm ${value(kind.sigma_m)}`);
    const terms = [...(kind.electric_dispersion ?? []), ...(kind.magnetic_dispersion ?? [])];
    if (terms.length)
        parts.push(`${terms.length} dispersion ${terms.length === 1 ? 'term' : 'terms'}`);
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
