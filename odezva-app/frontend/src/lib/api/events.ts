import type { Notification } from '$lib/generated/models';
import { getEventsUrl } from '$lib/generated/api';

/**
 * The server's events as an async stream. Yields `null` once the stream is
 * open, so a client can refetch what it may have missed before; ends with an
 * error when the connection drops, and quietly when `signal` aborts.
 */
export async function* events(signal: AbortSignal): AsyncGenerator<Notification | null> {
    if (signal.aborted) return;
    const source = new EventSource(getEventsUrl());
    const queue: (Notification | null)[] = [];
    let done = false;
    let failure: unknown;
    let wake: (() => void) | undefined;

    const finish = (error?: unknown) => {
        if (done) return;
        done = true;
        failure = error;
        source.close();
        wake?.();
    };
    source.onopen = () => {
        queue.push(null);
        wake?.();
    };
    source.onmessage = (event: MessageEvent<string>) => {
        try {
            queue.push(JSON.parse(event.data) as Notification);
            wake?.();
        } catch (error) {
            finish(error);
        }
    };
    // EventSource would retry by itself; the connection state decides
    // instead, so a dropped stream ends here.
    source.onerror = () => finish(new Error('The event stream was interrupted'));
    signal.addEventListener('abort', () => finish(), { once: true });

    try {
        while (true) {
            const next = queue.shift();
            if (next !== undefined) {
                yield next;
            } else if (done) {
                if (failure !== undefined && !signal.aborted) throw failure;
                return;
            } else {
                await new Promise<void>((resolve) => (wake = resolve));
                wake = undefined;
            }
        }
    } finally {
        finish();
    }
}
