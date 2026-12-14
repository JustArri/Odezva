import { defineConfig } from 'orval';

export default defineConfig({
    api: {
        input: {
            target: './openapi.json'
        },
        output: {
            target: './src/lib/generated/api.ts',
            schemas: './src/lib/generated/models',
            client: 'fetch',
            clean: true,
            override: {
                // Throws `ApiError` for error statuses, with the server's
                // message.
                mutator: {
                    path: './src/lib/api/fetch.ts',
                    name: 'apiFetch'
                }
            }
        }
    }
});
