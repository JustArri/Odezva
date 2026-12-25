// Playwright runs the tests and its config under bun, whose environment
// is all they read.
declare const process: { env: Record<string, string | undefined> };
