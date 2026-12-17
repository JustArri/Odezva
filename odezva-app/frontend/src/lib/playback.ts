/**
 * The frame playback shows `elapsed` frames' time after it started at frame
 * `from`, of `count`: whole frames, or, `smooth`, a fractional position
 * that wraps from the last frame to the first. Never behind `from` before
 * it wraps, however late or early the clock it is given.
 */
export function playbackPosition(
    from: number,
    elapsed: number,
    count: number,
    smooth: boolean
): number {
    if (count < 2) return 0;
    const ahead = Math.max(elapsed, 0);
    if (smooth) return (from + ahead) % (count - 1);
    return (Math.round(from) + Math.floor(ahead)) % count;
}
