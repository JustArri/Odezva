import type { ColormapId, Rgb } from '$lib/colormaps';
import type { Surface } from '$lib/isosurface';
import type { Streamline } from '$lib/streamlines';

/** A field through a volume of nodes, x outer and z inner, with nodes lines stay out of. */
export type Volume = {
    x: Float64Array;
    y: Float64Array;
    z: Float64Array;
    /** x, y and z parts, complex ones re, im interleaved. */
    fields: ({ data: Float64Array; complex: boolean } | null)[];
    skip: Uint8Array | null;
};

/** What value of a volume's field an isosurface follows: a component or the magnitude, at
 * an instant of the period (`phase`, degrees) or over it, linear or in dB under
 * `reference` down to `floor`. */
export type FieldValue = {
    component: 'x' | 'y' | 'z' | 'magnitude';
    part: 'phase' | 're' | 'im' | 'abs' | 'peak' | 'rms';
    phase: number;
    db?: { reference: number; floor: number };
};

export type GeometryRequest =
    | { kind: 'volume'; id: number; volume: Volume }
    | {
          kind: 'streams';
          id: number;
          volume: number;
          /** The instant, degrees, as Re{c·e^{jφ}}. */
          phase: number;
          count: number;
          colormap: ColormapId;
          dark: boolean;
      }
    | { kind: 'isoField'; id: number; volume: number; value: FieldValue; levels: number[] }
    | {
          kind: 'iso';
          id: number;
          grid: { x: Float64Array; y: Float64Array; z: Float64Array };
          values: Float64Array;
          skip: Uint8Array | null;
          levels: number[];
      };

/** Field lines as segments, two points each, colored in the working (linear) color space. */
export type StreamSegments = { positions: Float32Array; colors: Float32Array };
export type IsoSurface = Surface & { normals: Float32Array };

type Reply = { id: number; missing?: boolean; streams?: StreamSegments; surfaces?: IsoSurface[] };

const linear = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
};

/** Field lines as segments colored by strength, the strongest hundredth at the top. */
export function streamGeometry(lines: Streamline[], color: (t: number) => Rgb): StreamSegments {
    let points = 0;
    let segments = 0;
    for (const { strengths } of lines) {
        points += strengths.length;
        segments += Math.max(0, strengths.length - 1);
    }
    const all = new Float64Array(points);
    let at = 0;
    for (const { strengths } of lines) {
        all.set(strengths, at);
        at += strengths.length;
    }
    all.sort();
    const top = (points && all[Math.ceil(0.99 * (points - 1))]) || 1;
    const positions = new Float32Array(6 * segments);
    const colors = new Float32Array(6 * segments);
    // A lookup table: a line has thousands of points, a table 256 colors.
    const table = new Float32Array(3 * 256);
    for (let i = 0; i < 256; i++) {
        const rgb = color(i / 255);
        for (let c = 0; c < 3; c++) table[3 * i + c] = linear(rgb[c]);
    }
    at = 0;
    for (const { points, strengths } of lines) {
        for (let i = 0; i + 1 < strengths.length; i++) {
            for (let end = i; end <= i + 1; end++) {
                positions.set(points.subarray(3 * end, 3 * end + 3), at);
                const shade = 3 * Math.round(255 * Math.min(strengths[end] / top, 1));
                colors[at] = table[shade];
                colors[at + 1] = table[shade + 1];
                colors[at + 2] = table[shade + 2];
                at += 3;
            }
        }
    }
    return { positions, colors };
}

/** Makes field lines and isosurfaces in a worker, one request at a time. */
export class FieldGeometry {
    private worker: Worker;
    private next = 1;
    private waiting = new Map<number, (reply: Reply) => void>();
    /** The volumes sent, by their first field's data, newest last. */
    private volumes = new Map<Float64Array, { id: number; skip: unknown }>();

    constructor() {
        this.worker = new Worker(new URL('./fieldGeometry.worker.ts', import.meta.url), {
            type: 'module'
        });
        this.worker.onmessage = ({ data }: MessageEvent<Reply>) => {
            this.waiting.get(data.id)?.(data);
            this.waiting.delete(data.id);
        };
    }

    destroy() {
        this.worker.terminate();
        this.waiting.clear();
    }

    private ask(request: GeometryRequest, transfer: Transferable[] = []): Promise<Reply> {
        return new Promise((resolve) => {
            this.waiting.set(request.id, resolve);
            this.worker.postMessage(request, transfer);
        });
    }

    /** The id of a volume the worker holds, sending it when it is new. */
    volume(
        grid: Record<'x' | 'y' | 'z', ArrayLike<number>>,
        fields: ({ data: ArrayLike<number>; complex: boolean } | null)[],
        skip: ((node: number) => boolean) | undefined
    ): number {
        const first = fields.find(Boolean)?.data as Float64Array;
        const known = this.volumes.get(first);
        if (known && known.skip === skip) return known.id;
        const id = this.next++;
        this.volumes.delete(first);
        this.volumes.set(first, { id, skip });
        // As the worker keeps them: the latest two.
        for (const old of this.volumes.keys()) if (this.volumes.size > 2) this.volumes.delete(old);
        const copy = (a: ArrayLike<number>) =>
            a instanceof Float64Array ? a.slice() : Float64Array.from(a);
        const volume: Volume = {
            x: copy(grid.x),
            y: copy(grid.y),
            z: copy(grid.z),
            // Copied, so a view into a larger array sends only its part.
            fields: fields.map((f) => f && { data: copy(f.data), complex: f.complex }),
            skip: mask(grid, skip)
        };
        const buffers = [volume.x, volume.y, volume.z, ...volume.fields.map((f) => f?.data)]
            .filter((a): a is Float64Array => !!a)
            .map((a) => a.buffer);
        this.worker.postMessage({ kind: 'volume', id, volume } satisfies GeometryRequest, buffers);
        return id;
    }

    /** Field lines at `phase`; null when the worker no longer holds the volume. */
    async streams(
        volume: number,
        phase: number,
        count: number,
        colormap: ColormapId,
        dark: boolean
    ): Promise<StreamSegments | null> {
        const id = this.next++;
        const reply = await this.ask({ kind: 'streams', id, volume, phase, count, colormap, dark });
        if (reply.missing) {
            for (const [key, known] of this.volumes)
                if (known.id === volume) this.volumes.delete(key);
            return null;
        }
        return reply.streams ?? null;
    }

    /** Isosurfaces of a value of a volume the worker holds; null when it no longer does. */
    async isoField(
        volume: number,
        value: FieldValue,
        levels: number[]
    ): Promise<IsoSurface[] | null> {
        const id = this.next++;
        const reply = await this.ask({ kind: 'isoField', id, volume, value, levels });
        if (reply.missing) {
            for (const [key, known] of this.volumes)
                if (known.id === volume) this.volumes.delete(key);
            return null;
        }
        return reply.surfaces ?? [];
    }

    async iso(
        grid: Record<'x' | 'y' | 'z', ArrayLike<number>>,
        values: ArrayLike<number>,
        skip: ((node: number) => boolean) | undefined,
        levels: number[]
    ): Promise<IsoSurface[]> {
        const id = this.next++;
        const request = {
            kind: 'iso' as const,
            id,
            grid: {
                x: Float64Array.from(grid.x),
                y: Float64Array.from(grid.y),
                z: Float64Array.from(grid.z)
            },
            values: values instanceof Float64Array ? values.slice() : Float64Array.from(values),
            skip: mask(grid, skip),
            levels
        };
        const transfer: Transferable[] = [request.values.buffer];
        return (await this.ask(request, transfer)).surfaces ?? [];
    }
}

const masks = new WeakMap<(node: number) => boolean, Uint8Array>();

/** Skipped nodes as ones, kept for the test that gave them. */
function mask(
    grid: Record<'x' | 'y' | 'z', ArrayLike<number>>,
    skip: ((node: number) => boolean) | undefined
): Uint8Array | null {
    if (!skip) return null;
    const total = grid.x.length * grid.y.length * grid.z.length;
    const kept = masks.get(skip);
    if (kept?.length === total) return kept;
    const out = new Uint8Array(total);
    for (let node = 0; node < total; node++) if (skip(node)) out[node] = 1;
    masks.set(skip, out);
    return out;
}

/**
 * Work kept by key, up to `parallel` items made at a time: the one wanted first, then those
 * ahead of it, such as a period's next phases. What is wanted shows when it is made. A key
 * starting with `~` is not kept, as a series' frame, which changes with each.
 */
export class Lane<T> {
    private cache = new Map<string, T>();
    private running = new Set<string>();
    private wanted: { key: string; make: () => Promise<T | null> } | null = null;
    private ahead: { key: string; make: () => Promise<T | null> }[] = [];
    private generation = 0;

    constructor(
        private limit: number,
        private show: (value: T | null) => void,
        private drop: (value: T) => void,
        private parallel = 1
    ) {}

    /** Asks for `key`: shown now when kept, else once made. */
    want(
        key: string,
        make: () => Promise<T | null>,
        ahead: { key: string; make: () => Promise<T | null> }[] = []
    ) {
        this.wanted = { key, make };
        this.ahead = ahead;
        const kept = this.cache.get(key);
        if (kept !== undefined) this.show(kept);
        this.pump();
    }

    /** Wants nothing, which shows nothing. */
    stop() {
        this.wanted = null;
        this.ahead = [];
        this.show(null);
    }

    /** Forgets what is kept: it is stale. */
    clear() {
        this.generation++;
        this.cache.forEach(this.drop);
        this.cache.clear();
        this.running = new Set();
        this.pump();
    }

    has(value: T): boolean {
        for (const kept of this.cache.values()) if (kept === value) return true;
        return false;
    }

    private pump() {
        while (this.running.size < this.parallel) {
            const idle = ({ key }: { key: string }) =>
                !this.cache.has(key) && !this.running.has(key);
            const item =
                this.wanted && idle(this.wanted)
                    ? this.wanted
                    : this.ahead.find((other) => idle(other));
            if (!item) return;
            // What is ahead stops where the cache would drop what it made.
            if (item !== this.wanted && this.cache.size + this.running.size >= this.limit) return;
            this.start(item);
        }
    }

    private start(item: { key: string; make: () => Promise<T | null> }) {
        const running = this.running;
        running.add(item.key);
        const generation = this.generation;
        item.make().then((value) => {
            if (generation !== this.generation) {
                if (value !== null) this.drop(value);
                return;
            }
            running.delete(item.key);
            const keep = !item.key.startsWith('~');
            const current = item === this.wanted || (keep && item.key === this.wanted?.key);
            // What failed, or is not kept, is not made again.
            if ((value === null || !keep) && current) this.wanted = null;
            if (value === null) this.ahead = this.ahead.filter((other) => other !== item);
            if (value !== null && !keep && !current) this.drop(value);
            if (value !== null && keep) {
                this.cache.set(item.key, value);
                for (const [old, kept] of this.cache) {
                    if (this.cache.size <= this.limit) break;
                    if (old === this.wanted?.key) continue;
                    this.cache.delete(old);
                    this.drop(kept);
                }
            }
            if (current) this.show(value);
            this.pump();
        });
    }
}
