import { test, expect, type Page } from '@playwright/test';
import { call, details, newProject, open, row } from './api';

// A board drawn in the app: "Draw a board" makes a 20 × 10 mm outline with
// F.Cu, a core and B.Cu, and empty vias and parts.

/** A new project with a drawn board, F.Cu holding net "net"; its id. */
async function boardWithNet(page: Page, request: Parameters<typeof newProject>[0]) {
    const project = await newProject(request, 'Drawn board');
    await open(page, project);
    await page.getByRole('button', { name: 'Draw a board' }).click();
    await row(page, 'F.Cu').click();
    await page.getByRole('button', { name: 'Add a net' }).first().click();
    await expect(row(page, 'net')).toBeVisible();
    return project;
}

/** Clicks the layout at a fraction of the board's outline, from its lower left. */
async function clickBoard(page: Page, fx: number, fy: number) {
    const outline = page
        .getByRole('application', { name: 'Layout of the board' })
        .locator('polygon')
        .first();
    const box = (await outline.boundingBox())!;
    await page.mouse.click(box.x + fx * box.width, box.y + (1 - fy) * box.height);
}

async function openLayout(page: Page) {
    await page.getByRole('button', { name: 'Layout view' }).click();
    await page.getByRole('button', { name: 'Fit the view' }).click();
}

const nodes = async (request: Parameters<typeof details>[0], project: string, kind: string) =>
    (await details(request, project)).geometry.filter((node) => node.kind === kind);

test('a trace and a part drawn in the layout view; undo takes the part back', async ({
    page,
    request
}) => {
    const project = await boardWithNet(page, request);
    await openLayout(page);
    await page.keyboard.press('t');
    await clickBoard(page, 0.1, 0.5);
    await clickBoard(page, 0.4, 0.5);
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await nodes(request, project, 'copper')).length).toBe(1);

    await page.keyboard.press('c');
    await clickBoard(page, 0.7, 0.5);
    await expect.poll(async () => (await nodes(request, project, 'board_part')).length).toBe(1);
    await page.keyboard.press('Escape');
    const undo = page.getByRole('button', { name: 'Undo', exact: true });
    await expect(undo).toHaveAttribute('title', /board_part ‘R1’/);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await nodes(request, project, 'board_part')).length).toBe(0);
    expect(await nodes(request, project, 'copper')).toHaveLength(1);
});

test('a part’s element sits across its pads, and quick pad edits both land', async ({
    page,
    request
}) => {
    const project = await boardWithNet(page, request);
    await openLayout(page);
    await page.keyboard.press('c');
    await clickBoard(page, 0.5, 0.5);
    await expect.poll(async () => (await nodes(request, project, 'board_part')).length).toBe(1);
    const [part] = await nodes(request, project, 'board_part');

    // Pad 2 typed while pad 1's edit is still on its way.
    await page.getByRole('textbox', { name: 'Pad 1 net' }).fill('IN');
    await page.keyboard.press('Tab');
    await page.getByRole('textbox', { name: 'Pad 2 net' }).fill('OUT');
    await page.keyboard.press('Tab');
    await expect
        .poll(async () => {
            const { geometry } = await details(request, project);
            const node = geometry.find((n) => n.id === part.id) as unknown as {
                footprint: { pads: Record<string, string> };
            };
            return node.footprint.pads;
        })
        .toEqual({ '1': 'IN', '2': 'OUT' });

    await page.getByRole('button', { name: 'Add its element' }).click();
    await expect.poll(async () => (await details(request, project)).elements.length).toBe(1);
    const [element] = (await details(request, project)).elements;
    expect(element.parent).toBe(part.id);
    expect(element.position).toMatchObject({ anchor: { at: `${part.name}.1` } });
    expect(element.end).toMatchObject({ anchor: { at: `${part.name}.2` } });
});

test('adding copper layers keeps a dielectric between every two', async ({ page, request }) => {
    const project = await newProject(request, 'Layers');
    await open(page, project);
    const refused: string[] = [];
    page.on('response', (response) => {
        if (response.status() >= 400) refused.push(`${response.status()} ${response.url()}`);
    });
    await page.getByRole('button', { name: 'Draw a board' }).click();
    await page.getByRole('button', { name: 'Add a copper layer' }).click();
    await expect
        .poll(async () =>
            // The project lists nodes as they were made; the tree, by index.
            (await nodes(request, project, 'board_layer'))
                .sort((a, b) => a.index - b.index)
                .map((n) => n.name)
        )
        .toEqual(['F.Cu', 'core', 'In1.Cu', 'dielectric', 'B.Cu']);
    expect(refused).toEqual([]);
});

test('Export to KiCad downloads a footprint and a symbol', async ({ page, request }) => {
    await boardWithNet(page, request);
    await openLayout(page);
    await page.keyboard.press('t');
    await clickBoard(page, 0.1, 0.5);
    await clickBoard(page, 0.9, 0.5);
    await page.keyboard.press('Enter');
    await row(page, 'board 1').click();
    const downloads: string[] = [];
    page.on('download', (download) => downloads.push(download.suggestedFilename()));
    await page.getByRole('button', { name: 'Export to KiCad' }).click();
    await expect.poll(() => downloads.sort()).toEqual(['board_1.kicad_mod', 'board_1.kicad_sym']);
});

test('a gap under the clearance shows as a cross that follows the clearance', async ({
    page,
    request
}) => {
    const project = await newProject(request, 'Clearance');
    const pt = (x: string, y: string) => ({ x, y });
    const trace = (name: string, y: string, width: string) => ({
        kind: 'copper',
        name,
        shape: { type: 'path', width, ends: 'flat', points: [pt('2', y), pt('18', y)] }
    });
    // A spans y 4.5 to 5.5; B, 0.1 mm above it.
    await call(request, 'POST', `/projects/${project}/geometry`, {
        kind: 'board',
        name: 'b',
        clearance: '0.05',
        outline: { type: 'box', min: pt('0', '0'), max: pt('20', '10') },
        children: [
            {
                kind: 'board_layer',
                name: 'F.Cu',
                material: 1,
                copper: true,
                children: [
                    { kind: 'board_net', name: 'A', net: 'A', children: [trace('a', '5', '1')] },
                    {
                        kind: 'board_net',
                        name: 'B',
                        net: 'B',
                        children: [trace('b', '5.85', '0.5')]
                    }
                ]
            },
            { kind: 'board_layer', name: 'core', material: 0, thickness: '0.5' },
            { kind: 'board_layer', name: 'B.Cu', material: 1, copper: true }
        ]
    });
    await open(page, project);
    await openLayout(page);
    const layout = page.getByRole('application', { name: 'Layout of the board' });
    const cross = layout.locator('g > title', { hasText: "under the board's clearance" });
    await expect(layout.locator('polygon').first()).toBeVisible();
    await expect(cross).toHaveCount(0);

    await row(page, 'b').click();
    await page.getByRole('button', { name: 'Use 0.2 mm' }).click();
    await expect(cross).toHaveCount(1);
    await expect(cross).toHaveText(/is 0\.1 mm from .* of net B on F\.Cu/);
});

test('the layout adds nets, names parts by their kind and draws their elements', async ({
    page,
    request
}) => {
    const project = await boardWithNet(page, request);
    await openLayout(page);
    await page.getByRole('button', { name: 'New net' }).click();
    await page.getByRole('textbox', { name: "New net's name" }).fill('RF');
    await page.keyboard.press('Enter');
    await expect
        .poll(async () => (await nodes(request, project, 'board_net')).map((n) => n.name))
        .toContain('RF');
    await expect(page.getByRole('combobox', { name: 'Net' })).toHaveValue(
        String((await nodes(request, project, 'board_net')).find((n) => n.name === 'RF')!.id)
    );

    await page.keyboard.press('c');
    await page.getByRole('combobox', { name: 'Part' }).selectOption('C');
    await clickBoard(page, 0.5, 0.5);
    await expect
        .poll(async () => (await nodes(request, project, 'board_part')).map((n) => n.name))
        .toEqual(['C1']);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Add its element' }).click();
    await expect(
        page.getByRole('application', { name: 'Layout of the board' }).locator('text', {
            hasText: 'C1'
        })
    ).toBeVisible();

    // The tab's dot means unsaved changes.
    await expect(
        page.locator('a[aria-current="page"]').getByTitle('Unsaved changes')
    ).toBeVisible();
});

test('a trace past the outline shows a cross', async ({ page, request }) => {
    const project = await boardWithNet(page, request);
    const [net] = await nodes(request, project, 'board_net');
    await call(request, 'POST', `/projects/${project}/geometry`, {
        kind: 'copper',
        name: 'over',
        parent: net.id,
        shape: {
            type: 'path',
            width: '1',
            points: [
                { x: '15', y: '5' },
                { x: '20', y: '5' }
            ]
        }
    });
    await openLayout(page);
    await expect(
        page
            .getByRole('application', { name: 'Layout of the board' })
            .locator('g > title', { hasText: "past the board's outline" })
    ).toHaveCount(1);
});
