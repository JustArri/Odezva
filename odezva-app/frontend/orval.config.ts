import { defineConfig } from 'orval';

// One client per service. The mutators throw `ApiError` for error statuses,
// with the server's message, and prefix the service's address.
export default defineConfig({
    editor: {
        input: { target: './openapi-editor.json' },
        output: {
            target: './src/lib/generated/editor/api.ts',
            schemas: './src/lib/generated/editor/models',
            client: 'fetch',
            clean: true,
            override: { mutator: { path: './src/lib/api/fetch.ts', name: 'editorFetch' } }
        }
    },
    runtime: {
        input: { target: './openapi-runtime.json' },
        output: {
            target: './src/lib/generated/runtime/api.ts',
            schemas: './src/lib/generated/runtime/models',
            client: 'fetch',
            clean: true,
            override: { mutator: { path: './src/lib/api/fetch.ts', name: 'runtimeFetch' } }
        }
    }
});
