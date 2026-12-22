import { expect, test } from 'bun:test';
import { Lane } from './fieldGeometry';

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

test('a lane makes what is wanted first, then what is ahead, and keeps both', async () => {
    const made: string[] = [];
    const shown: (string | null)[] = [];
    const lane = new Lane<string>(
        10,
        (value) => shown.push(value),
        () => {}
    );
    const make = (key: string) => async () => (made.push(key), key);
    lane.want('a', make('a'), [
        { key: 'b', make: make('b') },
        { key: 'c', make: make('c') }
    ]);
    await settle();
    expect(made).toEqual(['a', 'b', 'c']);
    expect(shown).toEqual(['a']);
    // Kept: shown at once, not made again.
    lane.want('b', make('b'));
    expect(shown).toEqual(['a', 'b']);
    await settle();
    expect(made).toEqual(['a', 'b', 'c']);
});

test('what is wanted while busy goes before what is ahead', async () => {
    const made: string[] = [];
    const lane = new Lane<string>(
        10,
        () => {},
        () => {}
    );
    const make = (key: string) => async () => (made.push(key), key);
    lane.want('a', make('a'), [
        { key: 'b', make: make('b') },
        { key: 'c', make: make('c') }
    ]);
    lane.want('c', make('c'), [{ key: 'b', make: make('b') }]);
    await settle();
    expect(made).toEqual(['a', 'c', 'b']);
});

test('what failed or is not kept is not made again', async () => {
    let calls = 0;
    const shown: (string | null)[] = [];
    const lane = new Lane<string>(
        10,
        (value) => shown.push(value),
        () => {}
    );
    lane.want('a', async () => (calls++, null));
    await settle();
    lane.want('~', async () => (calls++, 'frame'));
    await settle();
    expect(calls).toBe(2);
    expect(shown).toEqual([null, 'frame']);
});

test('what is dropped from a full lane goes, and stopping shows nothing', async () => {
    const dropped: string[] = [];
    const shown: (string | null)[] = [];
    const lane = new Lane<string>(
        2,
        (value) => shown.push(value),
        (value) => dropped.push(value)
    );
    for (const key of ['a', 'b', 'c']) {
        lane.want(key, async () => key);
        await settle();
    }
    expect(dropped).toEqual(['a']);
    lane.stop();
    expect(shown.at(-1)).toBe(null);
});
