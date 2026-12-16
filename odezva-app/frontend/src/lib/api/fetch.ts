import type { ErrorCode } from '$lib/generated/editor/models';
import {
    editorServiceUrl,
    loadServices,
    runtimeTarget,
    serviceNames,
    type Service
} from './services';

/** An error answer of the API: its status, code and the server's message. */
export class ApiError extends Error {
    /** The machine-readable code, such as `not_found` or `not_runnable`. */
    readonly code: ErrorCode | null;

    constructor(
        public readonly status: number,
        message: string,
        /** The JSON body, such as a refused run's issues. */
        public readonly body?: unknown
    ) {
        super(message);
        this.name = 'ApiError';
        const code = body && typeof body === 'object' ? Reflect.get(body, 'code') : null;
        this.code = typeof code === 'string' ? (code as ErrorCode) : null;
    }
}

/** A service could not be reached at all. */
export class OfflineError extends Error {
    constructor(service: Service, cause: unknown, url?: string) {
        super(`The ${serviceNames[service]}${url ? ` at ${url}` : ''} is not reachable`, {
            cause
        });
        this.name = 'OfflineError';
    }
}

function parse(text: string, contentType: string | null): unknown {
    if (!text) return null;
    if (contentType?.includes('json')) return JSON.parse(text);
    return text;
}

function messageOf(body: unknown, status: number, statusText: string): string {
    if (typeof body === 'string' && body.trim()) return body.trim();
    if (body && typeof body === 'object') {
        const message = Reflect.get(body, 'message');
        if (typeof message === 'string' && message.trim()) return message.trim();
    }
    return `${status} ${statusText}`.trim();
}

/**
 * The fetch the generated API functions use, with `url` relative to the
 * service. Answers `{ data, status, headers }` for success and throws
 * `ApiError` otherwise.
 */
async function serviceFetch<T>(service: Service, url: string, options?: RequestInit): Promise<T> {
    await loadServices();
    const base = service === 'editor' ? editorServiceUrl() : runtimeTarget(url, options);
    let response: Response;
    try {
        response = await fetch(base + url, options);
    } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') throw error;
        throw new OfflineError(service, error, service === 'runtime' ? base : undefined);
    }
    const text = [204, 205, 304].includes(response.status) ? '' : await response.text();
    const body = parse(text, response.headers.get('content-type'));
    if (!response.ok) {
        throw new ApiError(
            response.status,
            messageOf(body, response.status, response.statusText),
            body
        );
    }
    return { data: body, status: response.status, headers: response.headers } as T;
}

export function editorFetch<T>(url: string, options?: RequestInit): Promise<T> {
    return serviceFetch('editor', url, options);
}

export function runtimeFetch<T>(url: string, options?: RequestInit): Promise<T> {
    return serviceFetch('runtime', url, options);
}

export function errorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
}

type Success = { status: 200 | 201 | 202 | 204 };

/**
 * Narrows a generated response to its success variants: `apiFetch` has
 * thrown for every other status already.
 */
export function ok<R extends { status: number }>(response: R): Extract<R, Success> {
    return response as Extract<R, Success>;
}
