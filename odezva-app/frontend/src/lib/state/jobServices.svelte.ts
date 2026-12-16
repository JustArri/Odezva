import * as api from '$lib/generated/runtime/api';
import type { Notification, ServiceStatus } from '$lib/generated/runtime/models';
import { ok } from '$lib/api/fetch';
import { appJobServices, loadServices, normalizeUrl, on } from '$lib/api/services';
import { runtimeConnection, type RuntimeConnection } from './connection.svelte';
import { leastBusy } from '$lib/jobServicePick';

export { busyness, leastBusy } from '$lib/jobServicePick';

/**
 * The job services the GUI runs jobs on: those the app was started with
 * (`--runtime`, given once per service) and those added in Settings, which
 * this browser remembers with any names given to them.
 */
export interface JobService {
    url: string;
    connection: RuntimeConnection;
    /** From the app's options rather than added here. */
    fromApp: boolean;
    /** What the service last reported of its load; null until it has. */
    status: ServiceStatus | null;
}

/** How a run picks its job service: the least busy, or one chosen each time. */
export type PickMode = 'auto' | 'ask';

interface Stored {
    added: string[];
    removed: string[];
    names: Record<string, string>;
    pick: PickMode;
}

const KEY = 'odezva-job-services';

function stored(): Stored {
    const empty: Stored = { added: [], removed: [], names: {}, pick: 'auto' };
    try {
        const value = JSON.parse(localStorage.getItem(KEY) ?? '{}');
        return {
            added: Array.isArray(value.added) ? value.added.filter(isText) : [],
            removed: Array.isArray(value.removed) ? value.removed.filter(isText) : [],
            names: value.names && typeof value.names === 'object' ? value.names : {},
            pick: value.pick === 'ask' ? 'ask' : 'auto'
        };
    } catch {
        return empty;
    }
}

const isText = (value: unknown): value is string => typeof value === 'string';

const settings = $state(stored());
const services = $state<JobService[]>([]);

function remember() {
    try {
        localStorage.setItem(KEY, JSON.stringify(settings));
    } catch {
        // Not remembered, still applied.
    }
}

export function jobServices(): JobService[] {
    return services;
}

export function jobService(url: string): JobService | undefined {
    return services.find((service) => service.url === url);
}

/** The service's name: the one given here, else what it reports, else its URL. */
export function serviceLabel(url: string): string {
    return settings.names[url] || jobService(url)?.status?.name || url.replace(/^https?:\/\//, '');
}

/** The name given to a service here; empty if none. */
export function givenName(url: string): string {
    return settings.names[url] ?? '';
}

export function pickMode(): PickMode {
    return settings.pick;
}

export function setPickMode(mode: PickMode) {
    settings.pick = mode;
    remember();
}

export function renameJobService(url: string, name: string) {
    if (name.trim()) settings.names[url] = name.trim();
    else delete settings.names[url];
    remember();
}

type Resync = (service: JobService) => Promise<unknown> | unknown;
type Handler = (service: JobService, notification: Notification) => void;
type Removed = (service: JobService) => void;

const resyncs = new Set<Resync>();
const handlers = new Set<Handler>();
const removals = new Set<Removed>();

/** Calls `resync` whenever any job service's event stream (re)opens. */
export function onJobServiceResync(resync: Resync) {
    resyncs.add(resync);
}

/** Calls `handler` with every job service's events. */
export function onJobServiceNotification(handler: Handler) {
    handlers.add(handler);
}

/** Calls `removed` when a job service is taken off the list. */
export function onJobServiceRemoved(removed: Removed) {
    removals.add(removed);
}

function connect(url: string, fromApp: boolean) {
    if (jobService(url)) return;
    services.push({ url, connection: runtimeConnection(url), fromApp, status: null });
    // The proxy `services` holds, so that later writes are seen.
    const service = jobService(url)!;
    service.connection.onResync(async () => {
        await refreshStatus(service);
        await Promise.allSettled([...resyncs].map((resync) => resync(service)));
    });
    service.connection.onNotification((notification) => {
        for (const handler of handlers) handler(service, notification);
        if (notification.type === 'Job' || notification.type === 'JobDeleted') {
            void refreshStatus(service);
        }
    });
    service.connection.start();
}

/** Adds the job service at `url`; answers the normalized URL. */
export function addJobService(url: string): string {
    const normalized = normalizeUrl(url);
    if (!/^https?:\/\/[^/\s]+/.test(normalized)) {
        throw new Error('A job service is an http:// or https:// address');
    }
    settings.removed = settings.removed.filter((known) => known !== normalized);
    if (!appJobServices().includes(normalized) && !settings.added.includes(normalized)) {
        settings.added.push(normalized);
    }
    remember();
    connect(normalized, appJobServices().includes(normalized));
    return normalized;
}

/** Takes a job service off the list; one from the app's options until re-added. */
export function removeJobService(url: string) {
    const index = services.findIndex((service) => service.url === url);
    if (index < 0) return;
    const [service] = services.splice(index, 1);
    service.connection.stop();
    settings.added = settings.added.filter((known) => known !== url);
    if (service.fromApp) settings.removed.push(url);
    remember();
    for (const removed of removals) removed(service);
}

async function refreshStatus(service: JobService) {
    if (service.connection.status !== 'online') return;
    try {
        service.status = ok(await api.status(on(service.url))).data;
    } catch {
        // Kept as last seen; the connection reports it offline.
    }
}

/** How often each connected service is asked how busy it is, ms. */
const STATUS_INTERVAL = 5000;
let started = false;

/** Connects to every job service on the list. Idempotent. */
export async function startJobServices() {
    if (started) return;
    started = true;
    await loadServices();
    for (const url of appJobServices()) {
        if (!settings.removed.includes(url)) connect(url, true);
    }
    for (const url of settings.added) connect(url, appJobServices().includes(url));
    setInterval(() => services.forEach((service) => void refreshStatus(service)), STATUS_INTERVAL);
}

/**
 * The connected service to run a job on: of those `hosts` accepts (the ones
 * hosting the setup's solver), the least busy.
 */
export function pickJobService(hosts: (url: string) => boolean): JobService | undefined {
    return leastBusy(
        services.filter((service) => service.connection.status === 'online' && hosts(service.url))
    );
}

/** A load summary for people, such as `1 running · 2 queued of 1 · load 0.8 / 16 cores`. */
export function describeLoad(status: ServiceStatus | null): string {
    if (!status) return 'load not known yet';
    const parts = [`${status.running} running`];
    if (status.queued) parts.push(`${status.queued} queued`);
    let text = `${parts.join(' · ')} of ${status.workers}`;
    const { load, cores } = status.machine;
    text += load != null ? ` · load ${load.toFixed(1)} / ${cores} cores` : ` · ${cores} cores`;
    return text;
}
