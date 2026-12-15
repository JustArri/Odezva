/** An error answer of the API: its status and the server's message. */
export class ApiError extends Error {
    constructor(
        public readonly status: number,
        message: string,
        /** The body when it is JSON, such as a rejected run's issues. */
        public readonly body?: unknown
    ) {
        super(message);
        this.name = 'ApiError';
    }
}

/** The server could not be reached at all. */
export class OfflineError extends Error {
    constructor(cause: unknown) {
        super('The Odezva server is not reachable', { cause });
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
 * The fetch every generated API function uses. Answers
 * `{ data, status, headers }` for success and throws `ApiError` otherwise.
 */
export async function apiFetch<T>(url: string, options?: RequestInit): Promise<T> {
    let response: Response;
    try {
        response = await fetch(url, options);
    } catch (error) {
        if (error instanceof DOMException && error.name === 'AbortError') throw error;
        throw new OfflineError(error);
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
