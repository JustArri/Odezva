// Lumped elements and discrete sources as schematic glyphs, the same in the
// 2D and 3D views: what a device does, not what package it comes in. A glyph
// is drawn along +x from −0.5 to 0.5, its leads on the axis.
import type { SymbolKind } from '$lib/loadSymbols';

export type GlyphPoint = [number, number];

/** A glyph's strokes, as polylines, its filled shapes, and its color. */
export type Glyph = { lines: GlyphPoint[][]; fills: GlyphPoint[][]; color: string | null };

/** Sources' and ports' colors; elements take the view's own. */
export const GLYPH_COLORS = { voltage: '#d9534f', current: '#3d8fd6', port: '#e8743b' };

/** Half the height of a part across the axis. */
const H = 0.14;

/** One part from `a` to `b` along x, at `y` across. */
function part(kind: 'r' | 'l' | 'c', a: number, b: number, y = 0): GlyphPoint[][] {
    const length = b - a;
    if (kind === 'r') {
        // A zigzag of three peaks each way between short leads.
        const [s, e] = [a + length * 0.15, b - length * 0.15];
        const step = (e - s) / 6;
        const zig: GlyphPoint[] = [
            [a, y],
            [s, y]
        ];
        for (let k = 0; k < 6; k++) zig.push([s + step * (k + 0.5), y + (k % 2 ? H : -H)]);
        zig.push([e, y], [b, y]);
        return [zig];
    }
    if (kind === 'l') {
        // Four humps.
        const [s, e] = [a + length * 0.12, b - length * 0.12];
        const r = (e - s) / 8;
        const coil: GlyphPoint[] = [[a, y]];
        for (let k = 0; k < 4; k++) {
            const center = s + r * (2 * k + 1);
            for (let i = 0; i <= 12; i++) {
                const t = Math.PI * (1 - i / 12);
                coil.push([center + r * Math.cos(t), y - r * Math.sin(t)]);
            }
        }
        coil.push([b, y]);
        return [coil];
    }
    const gap = Math.min(length * 0.12, H * 0.6);
    const m = (a + b) / 2;
    return [
        [
            [a, y],
            [m - gap, y]
        ],
        [
            [m + gap, y],
            [b, y]
        ],
        [
            [m - gap, y - H * 1.2],
            [m - gap, y + H * 1.2]
        ],
        [
            [m + gap, y - H * 1.2],
            [m + gap, y + H * 1.2]
        ]
    ];
}

/** A circle of radius `r` around the origin, closed. */
const ring = (r: number): GlyphPoint[] =>
    Array.from({ length: 49 }, (_, i) => {
        const t = (2 * Math.PI * i) / 48;
        return [r * Math.cos(t), r * Math.sin(t)];
    });

/** A rhombus with its corners at ±`r` on both axes, closed. */
const rhombus = (r: number): GlyphPoint[] => [
    [-r, 0],
    [0, -r],
    [r, 0],
    [0, r],
    [-r, 0]
];

/** A rectangle `w` by `h` around the origin, closed. */
const rect = (w: number, h: number): GlyphPoint[] => [
    [-w, -h],
    [w, -h],
    [w, h],
    [-w, h],
    [-w, -h]
];

/** The leads from the ends to ±`r`. */
const leads = (r: number): GlyphPoint[][] => [
    [
        [-0.5, 0],
        [-r, 0]
    ],
    [
        [r, 0],
        [0.5, 0]
    ]
];

/** An arrow along x from `a` to `b`: its shaft and its head, `w` wide. */
function arrow(a: number, b: number, w: number) {
    const s = Math.sign(b - a) || 1;
    const back = b - s * w * 1.4;
    return {
        shaft: [
            [a, 0],
            [back, 0]
        ] as GlyphPoint[],
        head: [
            [b, 0],
            [back, -w],
            [back, w]
        ] as GlyphPoint[]
    };
}

/** The glyph of `kind`. */
export function glyph(kind: SymbolKind): Glyph {
    switch (kind.type) {
        case 'rlc': {
            const n = kind.parts.length;
            if (!kind.parallel || n === 1) {
                const step = 1 / n;
                return {
                    lines: kind.parts.flatMap((each, k) =>
                        part(each, -0.5 + k * step, -0.5 + (k + 1) * step)
                    ),
                    fills: [],
                    color: null
                };
            }
            // Side by side between two rails.
            const pitch = H * 2.6;
            const inner = 0.38;
            const top = -((n - 1) / 2) * pitch;
            return {
                lines: [
                    ...leads(inner),
                    ...[-inner, inner].map((x): GlyphPoint[] => [
                        [x, top],
                        [x, -top]
                    ]),
                    ...kind.parts.flatMap((each, k) => part(each, -inner, inner, top + k * pitch))
                ],
                fills: [],
                color: null
            };
        }
        case 'diode': {
            // The triangle points the way forward current flows, to the bar.
            const s = kind.reverse ? -1 : 1;
            const w = H * 1.3;
            const [back, tip] = [-s * w * 0.8, s * w * 0.8];
            return {
                lines: [
                    [
                        [-0.5, 0],
                        [0.5, 0]
                    ],
                    [
                        [tip, -w],
                        [tip, w]
                    ]
                ],
                fills: [
                    [
                        [back, -w],
                        [back, w],
                        [tip, 0]
                    ]
                ],
                color: null
            };
        }
        case 'block': {
            // A circuit's pin, node 1, a dot by its end: at `position`, or at `end`
            // when reversed. Its ground, node 0, is the other end.
            const pin: GlyphPoint[][] =
                kind.reverse == null
                    ? []
                    : [
                          ring(H * 0.45).map(
                              ([x, y]): GlyphPoint => [x + (kind.reverse ? 1 : -1) * 0.13, y]
                          )
                      ];
            return { lines: [...leads(0.22), rect(0.22, H * 1.3)], fills: pin, color: null };
        }
        case 'voltage':
        case 'port': {
            // Its + and −: a voltage source holds E = V/p along its direction,
            // and E runs from + to −, so + is at `position` (the glyph's start)
            // unless reversed. A port, R in series with a source, is the same
            // source behind a box, its impedance. The − lies across the axis
            // so the leads' line never hides it.
            const s = kind.reverse ? -1 : 1;
            const r = 0.22;
            const [at, arm] = [-s * r * 0.48, r * 0.26];
            const body = kind.type === 'voltage' ? ring(r) : rect(r, r * 0.75);
            return {
                lines: [
                    ...leads(r),
                    body,
                    [
                        [at - arm, 0],
                        [at + arm, 0]
                    ],
                    [
                        [at, -arm],
                        [at, arm]
                    ],
                    [
                        [-at, -arm],
                        [-at, arm]
                    ]
                ],
                fills: [],
                color: GLYPH_COLORS[kind.type]
            };
        }
        case 'current': {
            // The arrow shows the current through the source, which leaves at
            // its head: the solver's J = −I/p along the direction runs from
            // `end` to `position` unless reversed. A rhombus tells it from the
            // voltage source's circle.
            const s = kind.reverse ? -1 : 1;
            const r = 0.24;
            const head = arrow(s * r * 0.55, -s * r * 0.55, r * 0.22);
            return {
                lines: [...leads(r), rhombus(r), head.shaft],
                fills: [head.head],
                color: GLYPH_COLORS.current
            };
        }
    }
}

/** The glyph's strokes and fills as SVG paths, `length` pixels long. */
export function glyphPaths(shape: Glyph, length: number) {
    const f = (n: number) => Number((n * length).toFixed(2));
    const path = (points: GlyphPoint[]) =>
        points.map(([x, y], k) => `${k ? 'L' : 'M'}${f(x)},${f(y)}`).join(' ');
    return {
        stroke: shape.lines.map(path).join(' '),
        fill: shape.fills.map((points) => `${path(points)} Z`).join(' ')
    };
}
