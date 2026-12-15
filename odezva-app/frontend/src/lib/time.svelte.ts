/** “< 1 s”, “3 s”, “2 min 5 s”, “1 h 4 min”. */
export function formatDuration(milliseconds: number): string {
    if (milliseconds < 1000) return '< 1 s';
    const seconds = Math.round(milliseconds / 1000);
    if (seconds < 60) return `${seconds} s`;
    const minutes = Math.floor(seconds / 60);
    if (minutes < 60) return `${minutes} min ${seconds % 60} s`;
    return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** “just now”, “5 min ago”, or a date for older times. */
export function formatAgo(iso: string, now: number): string {
    const time = Date.parse(iso);
    const seconds = (now - time) / 1000;
    if (seconds < 10) return 'just now';
    if (seconds < 60) return `${Math.round(seconds)} s ago`;
    if (seconds < 3600) return `${Math.round(seconds / 60)} min ago`;
    if (seconds < 86400) return `${Math.round(seconds / 3600)} h ago`;
    return formatDateTime(iso);
}

const clock = $state({ now: Date.now() });
setInterval(() => (clock.now = Date.now()), 1000);

/** The current time, updated every second, for live durations. */
export function now(): number {
    return clock.now;
}

export function formatDateTime(iso: string): string {
    const d = new Date(iso);
    const two = (n: number) => String(n).padStart(2, '0');
    return (
        `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ` +
        `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`
    );
}
