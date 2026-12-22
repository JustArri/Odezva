export type Rgb = [number, number, number];

/** Sequential maps run from zero for magnitudes; diverging ones have a neutral middle for signed values. */
export type ColormapKind = 'sequential' | 'diverging';

// Sampled at 33 even steps from matplotlib's tables, which define them.
const sampled = (hexes: string) => hexes.split(' ').map((hex) => `#${hex}`);

const VIRIDIS = sampled(
    '440154 470d60 48186a 482374 472d7b 453781 424086 3e4989 3b528b 375b8d 33638d 2f6b8e 2c728e 297a8e 26828e 23898e 21918c 1f988b 1fa088 22a785 28ae80 32b67a 3fbc73 4ec36b 5ec962 70cf57 84d44b 98d83e addc30 c2df23 d8e219 ece51b fde725'
);
const MAGMA = sampled(
    '000004 030312 0a0822 130d34 1d1147 29115a 36106b 440f76 51127c 5d177f 6a1c81 762181 832681 902a81 9c2e7f aa337d b73779 c43c75 d0416f dc4869 e75263 ef5d5e f56b5c f9795d fc8961 fd9869 fea772 feb67c fec488 fed395 fde2a3 fcf0b2 fcfdbf'
);
const INFERNO = sampled(
    '000004 040312 0b0724 150b37 210c4a 2f0a5b 3d0965 4a0c6b 57106e 64156e 71196e 7d1e6d 8a226a 972766 a32c61 b0315b bc3754 c73e4c d24644 db503b e45a31 eb6628 f1731d f68013 f98e09 fb9d07 fcac11 fbbc21 f9cb35 f5db4c f2ea69 f3f68a fcffa4'
);
const PLASMA = sampled(
    '0d0887 220690 310597 3f049c 4c02a1 5901a5 6600a7 7201a8 7e03a8 8a09a5 9511a1 a01a9c aa2395 b32c8e bc3587 c43e7f cc4778 d35171 da5a6a e06363 e66c5c eb7655 f0804e f58b47 f89540 fba139 fdac33 feb82c fdc527 fcd225 f8df25 f4ed27 f0f921'
);
const CIVIDIS = sampled(
    '00224e 00285b 002e6a 053371 1a386f 273e6e 32436d 3b496c 434e6c 4b546c 535a6d 5a5f6e 61656f 686a71 6f7073 767676 7d7c78 848279 8c8878 938e78 9b9476 a39a74 aba072 b4a76f bcae6c c4b468 cdbb63 d5c25e dec958 e7d150 f0d846 f9e03a fee838'
);
const TURBO = sampled(
    '30123b 392a73 4040a2 4456c7 466be3 4680f6 4294ff 37a8fa 28bceb 1ccdd8 18ddc2 1fe9af 32f298 4ef97d 6dfe62 8bff4b a4fc3c b9f635 cdec34 dfdf37 eecf3a f8be39 fdac34 fe962b fb7e21 f46617 eb500e df3f08 d02f05 be2102 a91601 920b01 7a0403'
);
const COOL_WARM = sampled(
    '3b4cc0 445acc 4e68d8 5875e1 6282ea 6c8ff1 779af7 82a6fb 8db0fe 98b9ff a3c2fe aec9fc b9d0f9 c3d5f4 ccd9ed d5dbe5 dddcdc e5d8d1 ecd3c5 f1ccb8 f5c4ac f7ba9f f7b093 f6a586 f4987a f08b6e eb7d62 e46e56 dd5f4b d44e41 ca3b37 be242e b40426'
);
const BLUE_WHITE_RED = sampled(
    '053061 0e4179 175290 1f63a8 2a71b2 3480b9 3f8ec0 529dc8 6bacd1 84bcd9 9bc9e0 aed3e6 c2ddec d4e6f1 e0ecf3 ecf2f5 f7f6f6 f9eee7 fbe5d8 fddcc9 fbccb4 f8bb9e f5aa89 ee9677 e48066 db6b55 d05548 c53e3d ba2832 ab162a 930e26 7c0722 67001f'
);

// CST's ramps, with Rainbow its default: even steps through pure hues.
const RAINBOW = ['#0000ff', '#00ffff', '#00ff00', '#ffff00', '#ff0000'];
const FIRE = ['#00ffff', '#0000ff', '#ff00ff', '#ff0000', '#ffff00'];
const INSPIRE = ['#00ff00', '#0000ff', '#ff00ff', '#ff0000', '#ffff00'];

// The app's own ramps follow the theme: near zero toward the surface.
const BLUE = {
    light: ['#f5f9fe', '#cce3fd', '#6aabf1', '#2370cd', '#0e3d7e'],
    dark: ['#141b22', '#0e3d7e', '#2370cd', '#6aabf1', '#cce3fd']
};
const BLUE_RED = {
    light: ['#0e3d7e', '#338ced', '#efefef', '#e5646f', '#8f1d2a'],
    dark: ['#84b9f3', '#1b64be', '#383838', '#c2414f', '#f5a3aa']
};

type Colormap = { name: string; kind: ColormapKind; light: string[]; dark?: string[] };

export const colormaps = {
    rainbow: { name: 'Rainbow', kind: 'sequential', light: RAINBOW },
    fire: { name: 'Fire', kind: 'sequential', light: FIRE },
    inspire: { name: 'Inspire', kind: 'sequential', light: INSPIRE },
    blue: { name: 'Blue (theme)', kind: 'sequential', ...BLUE },
    viridis: { name: 'Viridis', kind: 'sequential', light: VIRIDIS },
    magma: { name: 'Magma', kind: 'sequential', light: MAGMA },
    inferno: { name: 'Inferno', kind: 'sequential', light: INFERNO },
    plasma: { name: 'Plasma', kind: 'sequential', light: PLASMA },
    cividis: { name: 'Cividis', kind: 'sequential', light: CIVIDIS },
    turbo: { name: 'Turbo', kind: 'sequential', light: TURBO },
    gray: { name: 'Gray', kind: 'sequential', light: ['#000000', '#ffffff'] },
    blue_red: { name: 'Blue–red (theme)', kind: 'diverging', ...BLUE_RED },
    blue_white_red: { name: 'Blue–white–red', kind: 'diverging', light: BLUE_WHITE_RED },
    cool_warm: { name: 'Cool–warm', kind: 'diverging', light: COOL_WARM }
} satisfies Record<string, Colormap>;

export type ColormapId = keyof typeof colormaps;

/** CST's default for every field plot. */
export const DEFAULT_COLORMAPS: Record<ColormapKind, ColormapId> = {
    sequential: 'rainbow',
    diverging: 'rainbow'
};

export function isColormap(value: unknown): value is ColormapId {
    return typeof value === 'string' && Object.hasOwn(colormaps, value);
}

/** The maps of a kind, as `[id, name]`. */
export function colormapsOf(kind: ColormapKind): [ColormapId, string][] {
    return (Object.entries(colormaps) as [ColormapId, Colormap][])
        .filter(([, map]) => map.kind === kind)
        .map(([id, map]) => [id, map.name]);
}

const parsed = new Map<string, Rgb[]>();

function stops(id: ColormapId, dark: boolean): Rgb[] {
    const map: Colormap = colormaps[id];
    const hexes = (dark && map.dark) || map.light;
    const key = `${id}:${hexes === map.light ? 'light' : 'dark'}`;
    let out = parsed.get(key);
    if (!out) {
        out = hexes.map((color) => {
            const value = parseInt(color.slice(1), 16);
            return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
        });
        parsed.set(key, out);
    }
    return out;
}

/** The color of `t` in [0, 1] on a map; maps of the theme take its dark variant when `dark`. */
export function colormapColor(t: number, id: ColormapId, dark: boolean): Rgb {
    const list = stops(id, dark);
    const at = Math.min(Math.max(Number.isFinite(t) ? t : 0, 0), 1) * (list.length - 1);
    const index = Math.min(Math.floor(at), list.length - 2);
    const f = at - index;
    const [a, b] = [list[index], list[index + 1]];
    return [0, 1, 2].map((c) => Math.round(a[c] + (b[c] - a[c]) * f)) as Rgb;
}

/** Entries of a lookup table; odd, so a diverging map's middle has one of its own. */
export const TABLE_SIZE = 257;

const tables = new Map<string, Uint8Array>();

/** RGB triples of a map at `TABLE_SIZE` even steps, low to high. */
export function colormapTable(id: ColormapId, dark: boolean): Uint8Array {
    const key = `${id}:${dark}`;
    let table = tables.get(key);
    if (!table) {
        table = new Uint8Array(TABLE_SIZE * 3);
        for (let i = 0; i < TABLE_SIZE; i++) {
            table.set(colormapColor(i / (TABLE_SIZE - 1), id, dark), 3 * i);
        }
        tables.set(key, table);
    }
    return table;
}

/** A CSS gradient of a map, low to high, for a color bar or swatch. */
export function colormapGradient(id: ColormapId, dark: boolean, direction = 'to top'): string {
    const list = stops(id, dark);
    return `linear-gradient(${direction}, ${list.map((c) => `rgb(${c.join(' ')})`).join(', ')})`;
}
