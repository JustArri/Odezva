import * as editorApi from '$lib/generated/editor/api';
import * as runtimeApi from '$lib/generated/runtime/api';
import type { Notification as EditorNotification } from '$lib/generated/editor/models';
import type { Notification as RuntimeNotification } from '$lib/generated/runtime/models';
import { events } from '$lib/api/events';
import { loadServices, serviceUrl, type Service } from '$lib/api/services';

/** How often a service is asked again while it is unreachable, ms. */
const RETRY_INTERVAL = 3000;

export type ConnectionStatus = 'connecting' | 'online' | 'offline';

type Resync = () => Promise<unknown> | unknown;

/** The connection to one service: its status, version and events. */
class Connection<N> {
    #state = $state({ status: 'connecting' as ConnectionStatus, version: null as string | null });
    #handlers = new Set<(notification: N) => void>();
    #resyncs = new Set<Resync>();
    #started = false;

    constructor(
        readonly service: Service,
        private readonly version: () => Promise<{ data: unknown }>
    ) {}

    get status(): ConnectionStatus {
        return this.#state.status;
    }

    get serverVersion(): string | null {
        return this.#state.version;
    }

    get url(): string {
        return serviceUrl(this.service);
    }

    /** Calls `handler` with every event. Returns the unsubscribe function. */
    onNotification(handler: (notification: N) => void): () => void {
        this.#handlers.add(handler);
        return () => this.#handlers.delete(handler);
    }

    /**
     * Calls `resync` whenever the event stream (re)opens, when events may
     * have been missed: state modules refetch there.
     */
    onResync(resync: Resync): () => void {
        this.#resyncs.add(resync);
        return () => this.#resyncs.delete(resync);
    }

    start() {
        if (this.#started) return;
        this.#started = true;
        void this.#run();
    }

    async #run() {
        await loadServices();
        while (true) {
            try {
                this.#state.version = (await this.version()).data as string;
                const abort = new AbortController();
                for await (const notification of events<N>(
                    `${this.url}/api/events`,
                    abort.signal
                )) {
                    if (notification === null) {
                        this.#state.status = 'online';
                        await Promise.allSettled([...this.#resyncs].map((resync) => resync()));
                    } else {
                        for (const handler of this.#handlers) handler(notification);
                    }
                }
            } catch (error) {
                console.warn(`Odezva ${this.service} connection lost`, error);
            }
            this.#state.status = 'offline';
            await new Promise((resolve) => setTimeout(resolve, RETRY_INTERVAL));
        }
    }
}

export const editor = new Connection<EditorNotification>('editor', editorApi.version);
export const runtime = new Connection<RuntimeNotification>('runtime', runtimeApi.version);

/** Keeps the connections to both services, from the root layout. Idempotent. */
export function startConnections() {
    editor.start();
    runtime.start();
}
