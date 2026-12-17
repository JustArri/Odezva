import { expect, test } from 'bun:test';
import { playbackPosition } from './playback';

test('playback moves forward in whole frames and wraps to the first', () => {
    expect(playbackPosition(3, 0.9, 10, false)).toBe(3);
    expect(playbackPosition(3, 2.5, 10, false)).toBe(5);
    expect(playbackPosition(8, 3, 10, false)).toBe(1);
});

test('smooth playback wraps from the last frame to the first', () => {
    expect(playbackPosition(2.5, 1.25, 10, true)).toBe(3.75);
    expect(playbackPosition(8.5, 1, 10, true)).toBe(0.5);
});

test('playback never steps back, even for a clock read before its start', () => {
    expect(playbackPosition(4.2, -0.3, 10, true)).toBe(4.2);
    expect(playbackPosition(4, -0.3, 10, false)).toBe(4);
    const positions = Array.from({ length: 50 }, (_, frame) =>
        playbackPosition(1, frame * 0.37, 100, true)
    );
    expect(positions.every((position, i) => i === 0 || position > positions[i - 1])).toBe(true);
});
