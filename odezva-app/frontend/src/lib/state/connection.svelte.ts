import * as api from '$lib/generated/api';
import { events } from '$lib/api/events';
import type { Notification } from '$lib/generated/models';

/** How often the server is asked again while it is unreachable, ms. */
const RETRY_INTERVAL = 3000;

export type ConnectionStatus = 'connecting' | 'online' | 'offline';

const state = $state({
    status: 'connecting' as ConnectionStatus,
    version: null as string | null
});

export const connection = {
    get status() {
        return state.status;
    },
    get version() {
        return state.version;
    }
};

type Handler = (notification: Notification) => void;
type Resync = () => Promise<unknown> | unknown;

const handlers = new Set<Handler>();
const resyncs = new Set<Resync>();

/**
 * Calls `handler` with every server event. Returns the unsubscribe function.
 */
export function onNotification(handler: Handler): () => void {
    handlers.add(handler);
    return () => handlers.delete(handler);
}

/**
 * Calls `resync` whenever the event stream (re)opens, when events may have
 * been missed: state modules refetch there.
 */
export function onResync(resync: Resync): () => void {
    resyncs.add(resync);
    return () => resyncs.delete(resync);
}

let started = false;

/** Keeps the connection to the server, from the root layout. Idempotent. */
export function startConnection() {
    if (started) return;
    started = true;
    void run();
}

async function run() {
    while (true) {
        try {
            state.version = (await api.version()).data;
            const abort = new AbortController();
            for await (const notification of events(abort.signal)) {
                if (notification === null) {
                    state.status = 'online';
                    await Promise.allSettled([...resyncs].map((resync) => resync()));
                } else {
                    for (const handler of handlers) handler(notification);
                }
            }
        } catch (error) {
            console.warn('Odezva server connection lost', error);
        }
        state.status = 'offline';
        await new Promise((resolve) => setTimeout(resolve, RETRY_INTERVAL));
    }
}
