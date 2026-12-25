import { test, expect } from '@playwright/test';

test('the app opens', async ({ page }) => {
    await page.goto('/');
    await expect(page.locator('body')).toContainText(/project/i);
});
