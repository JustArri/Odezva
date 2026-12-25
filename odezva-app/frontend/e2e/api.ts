import { expect, type APIRequestContext, type Page } from '@playwright/test';

/** The editor `e2e/run.sh` started: the tests set their projects up here. */
export const editor = `http://127.0.0.1:${Number(process.env.E2E_PORT ?? 8194)}/api`;

export async function call<T = unknown>(
    request: APIRequestContext,
    method: 'GET' | 'POST' | 'PATCH' | 'DELETE',
    path: string,
    data?: unknown
): Promise<T> {
    const response = await request.fetch(editor + path, { method, data });
    expect(response.ok(), `${method} ${path}: ${await response.text()}`).toBeTruthy();
    const text = await response.text();
    return (text ? JSON.parse(text) : null) as T;
}

/** A new 3D project, 1 to 6 GHz; its id. */
export async function newProject(request: APIRequestContext, name: string): Promise<string> {
    const made = await call<{ id?: string; summary?: { id: string } }>(
        request,
        'POST',
        '/projects',
        {
            name,
            dimension: 'three',
            frequencies_of_interest: { start: '1', end: '6' }
        }
    );
    return made.summary?.id ?? made.id!;
}

export async function importBoard(
    request: APIRequestContext,
    project: string,
    fileName: string,
    content: string
) {
    await call(request, 'POST', `/projects/${project}/geometry/boards`, {
        name: 'board',
        file_name: fileName,
        content
    });
}

type Node = { id: number; name: string; kind: string; parent: number | null; index: number };
type Details = {
    geometry: Node[];
    elements: {
        id: number;
        name: string;
        parent: number | null;
        position: unknown;
        end: unknown;
    }[];
};

export const details = (request: APIRequestContext, project: string) =>
    call<Details>(request, 'GET', `/projects/${project}`);

/** Opens a project's section in the app. */
export async function open(page: Page, project: string, section = 'geometry') {
    await page.goto(`/projects/${project}/${section}`);
    await expect(page.getByRole('listbox', { name: 'Geometry' })).toBeVisible();
}

/** The geometry tree's row of the node or load named `name`. */
export const row = (page: Page, name: string) =>
    page
        .getByRole('listbox', { name: 'Geometry' })
        .getByRole('option')
        .filter({ has: page.getByText(name, { exact: true }) });

/** The tree's selected row. */
export const selectedRow = (page: Page) =>
    page.getByRole('listbox', { name: 'Geometry' }).locator('[aria-selected="true"]');
