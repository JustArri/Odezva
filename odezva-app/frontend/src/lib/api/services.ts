/** The two services the GUI talks to, each on its own. */
export type Service = 'editor' | 'runtime';

export const serviceNames: Record<Service, string> = {
    editor: 'project editor',
    runtime: 'job service'
};

const DEFAULT_PORTS: Record<Service, number> = { editor: 8081, runtime: 8082 };

const urls: Record<Service, string> = { editor: '', runtime: '' };
let loading: Promise<void> | undefined;

/**
 * Reads the services' addresses from the app's `/config.json`; a missing
 * address means the GUI's host on the service's default port.
 */
export function loadServices(): Promise<void> {
    loading ??= (async () => {
        let config: Partial<Record<Service, string | null>> = {};
        try {
            const response = await fetch('/config.json');
            if (response.headers.get('content-type')?.includes('json')) {
                config = await response.json();
            }
        } catch {
            // Without the app (a dev server), the defaults apply.
        }
        for (const service of ['editor', 'runtime'] as const) {
            urls[service] =
                config[service] ??
                `${location.protocol}//${location.hostname}:${DEFAULT_PORTS[service]}`;
        }
    })();
    return loading;
}

/** A service's base URL; empty until `loadServices` has finished. */
export function serviceUrl(service: Service): string {
    return urls[service];
}
