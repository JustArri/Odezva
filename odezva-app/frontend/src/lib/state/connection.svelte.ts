import * as editorApi from '$lib/generated/editor/api';
import * as runtimeApi from '$lib/generated/runtime/api';
import type { Notification as EditorNotification } from '$lib/generated/editor/models';
import type { Notification as RuntimeNotification } from '$lib/generated/runtime/models';
import { events } from '$lib/api/events';
import { editorServiceUrl, loadServices, on, type Service } from '$lib/api/services';

/** How often a service is asked again while it is unreachable, ms. */
const RETRY_INTERVAL = 3000;

export type ConnectionStatus = 'connecting' | 'online' | 'offline';

type Resync = () => Promise<unknown> | unknown;

/** The connection to one service: its status, version and events. */
export class Connection<N> {
    #state = $state({ status: 'connecting' as ConnectionStatus, version: null as string | null });
    #handlers = new Set<(notification: N) => void>();
    #resyncs = new Set<Resync>();
    #started = false;
    #stopped = false;
    #abort: AbortController | null = null;

    constructor(
        readonly service: Service,
        private readonly base: () => string,
        private readonly version: () => Promise<{ data: unknown }>
    ) {}

    get status(): ConnectionStatus {
        return this.#state.status;
    }

    get serverVersion(): string | null {
        return this.#state.version;
    }

    get url(): string {
        return this.base();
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

    /** Closes the connection for good, as when a job service is removed. */
    stop() {
        this.#stopped = true;
        this.#abort?.abort();
    }

    async #run() {
        await loadServices();
        while (!this.#stopped) {
            try {
                this.#state.version = (await this.version()).data as string;
                this.#abort = new AbortController();
                for await (const notification of events<N>(
                    `${this.url}/api/events`,
                    this.#abort.signal
                )) {
                    if (notification === null) {
                        this.#state.status = 'online';
                        await Promise.allSettled([...this.#resyncs].map((resync) => resync()));
                    } else {
                        for (const handler of this.#handlers) handler(notification);
                    }
                }
            } catch (error) {
                if (!this.#stopped) console.warn(`Odezva ${this.url} connection lost`, error);
            }
            if (this.#stopped) return;
            this.#state.status = 'offline';
            await new Promise((resolve) => setTimeout(resolve, RETRY_INTERVAL));
        }
    }
}

export type RuntimeConnection = Connection<RuntimeNotification>;

export const editor = new Connection<EditorNotification>(
    'editor',
    editorServiceUrl,
    editorApi.version
);

/** A connection to the job service at `url`. */
export function runtimeConnection(url: string): RuntimeConnection {
    return new Connection<RuntimeNotification>(
        'runtime',
        () => url,
        () => runtimeApi.version(on(url))
    );
}
