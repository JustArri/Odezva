import { test, expect, type Page } from '@playwright/test';
import { details, importBoard, newProject, open, row, selectedRow } from './api';
import { resistorBoard } from './fixtures';

// A KiCad board with resistor R1 in the middle of its 10 mm square, between
// two traces.

/** Looks straight down on the board and clicks the middle of the view. */
async function clickMiddleFromTop(page: Page) {
    // Fitting turns the view back to its first direction: fit first.
    await page.getByRole('button', { name: 'Fit the view' }).click();
    // The cube's faces are turned in 3D, where a pointer click at a
    // face's box can land on its neighbor: press the button itself.
    await page.getByRole('button', { name: 'View from top', exact: true }).dispatchEvent('click');
    await page.waitForTimeout(500);
    const canvas = page.locator('canvas').first();
    const box = (await canvas.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
}

test('a part clicked in the 3D view shows in the tree', async ({ page, request }) => {
    const project = await newProject(request, 'KiCad pick');
    await importBoard(request, project, 'resistor.kicad_pcb', resistorBoard);
    await open(page, project);
    await clickMiddleFromTop(page);
    const selected = selectedRow(page);
    await expect(selected).toBeVisible();
    await expect(selected).toContainText('R1');
});

test('hiding a board’s parts hides their elements in the views', async ({ page, request }) => {
    const project = await newProject(request, 'KiCad hide');
    await importBoard(request, project, 'resistor.kicad_pcb', resistorBoard);
    const { elements } = await details(request, project);
    expect(elements.map((e) => e.name)).toContain('R1');
    await open(page, project);
    const parts = row(page, 'parts');
    await parts.getByRole('button', { name: 'Expand' }).click();
    const element = page
        .getByRole('listbox', { name: 'Geometry' })
        .locator('[role="option"][title="element R1"]');
    await expect(element).toBeVisible();
    await parts.hover();
    await parts.getByRole('button', { name: 'Hidden in the views' }).click();
    // Seen, the element's symbol in the middle would take the click.
    await clickMiddleFromTop(page);
    await page.waitForTimeout(500);
    await expect(element).toHaveAttribute('aria-selected', 'false');
});
