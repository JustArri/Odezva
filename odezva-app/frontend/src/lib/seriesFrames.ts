import type { NpyArray } from '$lib/api/npy';
import { frameOf } from '$lib/fieldMap';

/** What one request for frames aims at; a larger frame comes alone. */
export const CHUNK_BYTES = 8 * 1024 * 1024;
/** What the frames kept in memory may take together, at least four chunks. */
export const KEPT_BYTES = 128 * 1024 * 1024;
/** Chunks fetched ahead of the frame shown, as playback goes on. */
const AHEAD = 2;

/** Fetches frames `start` to `start + count` of the series `name`. */
export type FetchFrames = (name: string, start: number, count: number) => Promise<NpyArray>;

/**
 * Frames of series that share their first axis, such as a field's
 * components over time, fetched a chunk at a time as they are asked for
 * rather than whole: a large monitor's series can take gigabytes.
 */
export class SeriesFrames {
    /** Frames along the first axis. */
    readonly count: number;
    /** Frames per chunk. */
    readonly chunk: number;
    private readonly keep: number;
    private readonly chunks = new Map<number, Record<string, NpyArray>>();
    private readonly pending = new Set<number>();
    // Chunks that failed are not asked for again.
    private readonly failures = new Set<number>();

    constructor(
        private readonly names: string[],
        shape: number[],
        complex: boolean,
        private readonly fetch: FetchFrames,
        private readonly loaded: () => void,
        private readonly failed: (error: unknown) => void = () => {}
    ) {
        this.count = shape[0] ?? 0;
        const values = shape.slice(1).reduce((product, n) => product * n, 1);
        const frameBytes = Math.max(values * 8 * (complex ? 2 : 1), 1);
        this.chunk = Math.max(1, Math.min(this.count, Math.floor(CHUNK_BYTES / frameBytes)));
        const chunkBytes = this.chunk * frameBytes * Math.max(names.length, 1);
        this.keep = Math.max(AHEAD + 2, Math.floor(KEPT_BYTES / chunkBytes));
    }

    /**
     * Each series at a fractional frame `position`, blended linearly between
     * the two frames around it, or null until they have loaded. Asks for
     * what is missing and the chunks after, as playback goes on.
     */
    at(position: number): Record<string, NpyArray> | null {
        if (this.count === 0) return null;
        const low = Math.min(Math.max(Math.floor(position), 0), this.count - 1);
        const fraction = low + 1 < this.count ? Math.max(position - low, 0) : 0;
        const high = fraction > 0 ? low + 1 : low;
        const first = this.frames(low);
        const second = high === low ? first : this.frames(high);
        const at = Math.floor(high / this.chunk);
        for (let next = at + 1; next <= at + AHEAD && next * this.chunk < this.count; next++)
            this.request(next);
        if (!first || !second) return null;
        if (high === low) return first;
        const out: Record<string, NpyArray> = {};
        for (const name of this.names) {
            const [a, b] = [first[name].data, second[name].data];
            const data = new Float64Array(a.length);
            for (let i = 0; i < a.length; i++) data[i] = a[i] + fraction * (b[i] - a[i]);
            out[name] = { shape: first[name].shape, complex: first[name].complex, data };
        }
        return out;
    }

    /** Frame `index` of each series, or null, asking for its chunk. */
    private frames(index: number): Record<string, NpyArray> | null {
        const at = Math.floor(index / this.chunk);
        const chunk = this.chunks.get(at);
        if (!chunk) {
            this.request(at);
            return null;
        }
        // Most recently used last.
        this.chunks.delete(at);
        this.chunks.set(at, chunk);
        const out: Record<string, NpyArray> = {};
        for (const name of this.names) out[name] = frameOf(chunk[name], index - at * this.chunk);
        return out;
    }

    private request(at: number) {
        if (this.chunks.has(at) || this.pending.has(at) || this.failures.has(at)) return;
        this.pending.add(at);
        const start = at * this.chunk;
        const count = Math.min(this.chunk, this.count - start);
        Promise.all(this.names.map((name) => this.fetch(name, start, count)))
            .then((arrays) => {
                this.chunks.set(
                    at,
                    Object.fromEntries(this.names.map((name, i) => [name, arrays[i]]))
                );
                while (this.chunks.size > this.keep)
                    this.chunks.delete(this.chunks.keys().next().value!);
                this.loaded();
            })
            .catch((error) => {
                this.failures.add(at);
                this.failed(error);
            })
            .finally(() => this.pending.delete(at));
    }
}
