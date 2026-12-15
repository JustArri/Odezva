import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// Without the app's `/config.json`, the GUI finds the editor and the job
// service on this host's ports 8081 and 8082.
export default defineConfig({
    plugins: [sveltekit(), tailwindcss()],
    server: { port: 5173 }
});
