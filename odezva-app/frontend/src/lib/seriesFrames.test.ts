import { expect, test } from 'bun:test';
import type { NpyArray } from '$lib/api/npy';
import { CHUNK_BYTES, SeriesFrames } from './seriesFrames';

/** A series of `count` frames of `size` values, each frame k holding k + name's offset. */
function fetcher(size: number, offsets: Record<string, number>) {
    const asked: [string, number, number][] = [];
    const fetch = async (name: string, start: number, count: number): Promise<NpyArray> => {
        asked.push([name, start, count]);
        const data = new Float64Array(count * size);
        for (let k = 0; k < count; k++)
            data.fill(start + k + offsets[name], k * size, (k + 1) * size);
        return { shape: [count, size], complex: false, data };
    };
    return { asked, fetch };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

test('fetches the chunk asked for and two ahead, then serves frames from them', async () => {
    const size = CHUNK_BYTES / 8 / 4; // four frames per chunk
    const { asked, fetch } = fetcher(size, { x: 0, y: 100 });
    let loaded = 0;
    const series = new SeriesFrames(['x', 'y'], [10, size], false, fetch, () => loaded++);
    expect(series.chunk).toBe(4);
    expect(series.at(1)).toBe(null);
    await settle();
    expect(loaded).toBe(3);
    expect(asked).toEqual([
        ['x', 0, 4],
        ['y', 0, 4],
        ['x', 4, 4],
        ['y', 4, 4],
        ['x', 8, 2],
        ['y', 8, 2]
    ]);
    const frames = series.at(1)!;
    expect(frames.x.shape).toEqual([size]);
    expect([frames.x.data[0], frames.y.data[size - 1]]).toEqual([1, 101]);
});

test('blends between frames across a chunk boundary', async () => {
    const size = CHUNK_BYTES / 8 / 4;
    const { fetch } = fetcher(size, { x: 0 });
    const series = new SeriesFrames(['x'], [10, size], false, fetch, () => {});
    series.at(3.25);
    await settle();
    expect(series.at(3.25)!.x.data[0]).toBeCloseTo(3.25);
});

test('the last chunk is shorter, and a small series comes whole', async () => {
    const { asked, fetch } = fetcher(3, { values: 0 });
    const series = new SeriesFrames(['values'], [5, 3], false, fetch, () => {});
    expect(series.chunk).toBe(5);
    series.at(4);
    await settle();
    expect(asked).toEqual([['values', 0, 5]]);
    expect(series.at(4)!.values.data[2]).toBe(4);
});

test('a chunk that fails is not asked for again', async () => {
    let calls = 0;
    const errors: unknown[] = [];
    const series = new SeriesFrames(
        ['x'],
        [2, 1],
        false,
        async () => {
            calls++;
            throw new Error('gone');
        },
        () => {},
        (error) => errors.push(error)
    );
    series.at(0);
    await settle();
    series.at(0);
    await settle();
    expect([calls, errors.length]).toEqual([1, 1]);
});
