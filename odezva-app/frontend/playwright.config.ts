import { defineConfig } from '@playwright/test';

// End-to-end tests drive the built app in a headless browser. Run them
// with `e2e/run.sh`, which starts an editor, a job service and the app of
// their own on E2E_PORT and the two ports after it; the editor keeps its
// projects in a fresh temporary directory, so no one's saved projects are
// seen or touched.
const port = Number(process.env.E2E_PORT ?? 8194);

export default defineConfig({
    testDir: 'e2e',
    workers: 1,
    timeout: 60_000,
    expect: { timeout: 10_000 },
    reporter: [['list']],
    use: {
        baseURL: `http://127.0.0.1:${port + 2}`,
        viewport: { width: 1600, height: 1000 },
        screenshot: 'only-on-failure',
        trace: 'retain-on-failure'
    }
});
