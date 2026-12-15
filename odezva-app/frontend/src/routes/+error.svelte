<script lang="ts">
    import { page } from '$app/state';
</script>

<div class="p-8">
    <h1 class="text-base font-semibold">{page.status}</h1>
    <p class="text-muted mt-2">{page.error?.message}</p>
    <a href="/" class="text-accent mt-4 inline-block hover:underline">Back to projects</a>
</div>
