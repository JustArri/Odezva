/** The services the GUI talks to: one project editor and any number of job services. */
export type Service = 'editor' | 'runtime';

export const serviceNames: Record<Service, string> = {
    editor: 'project editor',
    runtime: 'job service'
};

const DEFAULT_PORTS: Record<Service, number> = { editor: 8081, runtime: 8082 };

let editorUrl = '';
let appRuntimes: string[] = [];
let loading: Promise<void> | undefined;

/** A URL without its trailing slashes, so that one service has one key. */
export function normalizeUrl(url: string): string {
    return url.trim().replace(/\/+$/, '');
}

/**
 * Reads the services' addresses from the app's `/config.json`; a missing
 * address means the GUI's host on the service's default port.
 */
export function loadServices(): Promise<void> {
    loading ??= (async () => {
        let config: { editor?: string | null; runtimes?: string[]; runtime?: string | null } = {};
        try {
            const response = await fetch('/config.json');
            if (response.headers.get('content-type')?.includes('json')) {
                config = await response.json();
            }
        } catch {
            // Without the app (a dev server), the defaults apply.
        }
        const fallback = (service: Service) =>
            `${location.protocol}//${location.hostname}:${DEFAULT_PORTS[service]}`;
        editorUrl = config.editor ?? fallback('editor');
        // Without the app, the dev server may name job services, each by a
        // port on the GUI's host or a URL, as
        // `VITE_RUNTIMES=8082,http://station:8082`.
        const named = ((import.meta.env.VITE_RUNTIMES as string | undefined) ?? '')
            .split(',')
            .map((entry) => entry.trim())
            .filter(Boolean)
            .map((entry) =>
                /^\d+$/.test(entry) ? `${location.protocol}//${location.hostname}:${entry}` : entry
            );
        const runtimes = config.runtimes?.length
            ? config.runtimes
            : config.runtime
              ? [config.runtime]
              : named.length
                ? named
                : [fallback('runtime')];
        appRuntimes = [...new Set(runtimes.map(normalizeUrl))];
    })();
    return loading;
}

/** The editor's base URL; empty until `loadServices` has finished. */
export function editorServiceUrl(): string {
    return editorUrl;
}

/** The job services the app was started with, in its order. */
export function appJobServices(): string[] {
    return appRuntimes;
}

// Which job service each job lives on: job ids are unique across services,
// so calls about a job go to the service that has it.
const homes = new Map<string, string>();

export function setJobHome(job: string, service: string) {
    homes.set(job, service);
}

export function forgetJob(job: string) {
    homes.delete(job);
}

/** The job service a job lives on, if the GUI has seen it. */
export function jobHome(job: string): string | undefined {
    return homes.get(job);
}

/** The base URL of the job service a job lives on; the first one if unknown. */
export function jobServiceUrl(job: string): string {
    return homes.get(job) ?? appRuntimes[0] ?? '';
}

const TARGET = Symbol('jobService');

/** Request options that send a generated API call to the job service at `url`. */
export function on(url: string): RequestInit {
    return { [TARGET]: url } as RequestInit;
}

/**
 * The job service a runtime API call goes to: the one `on` named, else the
 * one that has the job its path names, else the first.
 */
export function runtimeTarget(path: string, options?: RequestInit): string {
    const named = options && (options as Record<symbol, unknown>)[TARGET];
    if (typeof named === 'string') return named;
    const job = /\/api\/jobs\/([0-9a-f-]{36})/.exec(path)?.[1];
    return job ? jobServiceUrl(job) : (appRuntimes[0] ?? '');
}
