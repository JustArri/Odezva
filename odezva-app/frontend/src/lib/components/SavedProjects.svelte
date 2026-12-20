<script lang="ts">
    import { goto } from '$app/navigation';
    import Icon from '@iconify/svelte';
    import folderIcon from '@iconify-icons/lucide/folder';
    import folderOpenIcon from '@iconify-icons/lucide/folder-open';
    import folderPlusIcon from '@iconify-icons/lucide/folder-plus';
    import pencilIcon from '@iconify-icons/lucide/pencil';
    import fileXIcon from '@iconify-icons/lucide/file-x';
    import * as api from '$lib/generated/editor/api';
    import type { SavedProject } from '$lib/generated/editor/models';
    import { errorMessage } from '$lib/api/fetch';
    import { openProjects } from '$lib/state/projects.svelte';
    import {
        refreshSaved,
        savedFolders,
        savedProjects,
        savedStatus
    } from '$lib/state/saved.svelte';
    import { ask } from '$lib/state/dialog.svelte';
    import { formatAgo, formatDateTime, now } from '$lib/time.svelte';

    type Sort = 'name' | 'modified' | 'created';
    type Folder = { path: string; name: string; projects: SavedProject[]; folders: Folder[] };

    const stored = (key: string) =>
        typeof localStorage === 'undefined' ? null : localStorage.getItem(key);

    let busy = $state<string | null>(null);
    let error = $state<string | null>(null);
    let filter = $state('');
    let sort = $state<Sort>((stored('odezva.saved.sort') as Sort | null) ?? 'name');
    let collapsed = $state<string[]>(JSON.parse(stored('odezva.saved.collapsed') ?? '[]'));
    /**
     * The folder being renamed (`from`, its path as typed), or created
     * (`from` null) in the folder `parent` (`''` the top) under the name typed.
     */
    let editing = $state<{ from: string | null; path: string; parent: string } | null>(null);
    /** The dragged project's id, or the dragged folder's path. */
    /** The project being renamed, under the name typed. */
    let renaming = $state<{ id: string; name: string } | null>(null);
    let dragged = $state<string | null>(null);
    let draggedFolder = $state<string | null>(null);
    let dropTarget = $state<string | null>(null);

    $effect(() => localStorage.setItem('odezva.saved.sort', sort));
    $effect(() => localStorage.setItem('odezva.saved.collapsed', JSON.stringify(collapsed)));

    function focus(input: HTMLInputElement) {
        input.focus();
        input.select();
    }

    const isOpen = (id: string) => openProjects().some((project) => project.id === id);

    function compare(a: SavedProject, b: SavedProject): number {
        const byName = () =>
            (a.name ?? '￿').localeCompare(b.name ?? '￿', undefined, { sensitivity: 'base' });
        if (sort === 'name') return byName();
        // Newest first; projects without a date last.
        const time = (project: SavedProject) => {
            const value = sort === 'modified' ? project.modified : project.created;
            return value ? Date.parse(value) : -Infinity;
        };
        return time(b) - time(a) || byName();
    }

    const tree = $derived.by(() => {
        const root: Folder = { path: '', name: '', projects: [], folders: [] };
        const byPath = new Map([['', root]]);
        const folder = (path: string): Folder => {
            let found = byPath.get(path);
            if (!found) {
                const cut = path.lastIndexOf('/');
                found = { path, name: path.slice(cut + 1), projects: [], folders: [] };
                byPath.set(path, found);
                folder(cut < 0 ? '' : path.slice(0, cut)).folders.push(found);
            }
            return found;
        };
        for (const path of savedFolders()) folder(path);
        for (const project of savedProjects()) folder(project.folder).projects.push(project);
        for (const each of byPath.values()) {
            each.projects.sort(compare);
            each.folders.sort((a, b) =>
                a.name.localeCompare(b.name, undefined, { sensitivity: 'base' })
            );
        }
        return root;
    });

    const matches = $derived.by(() => {
        const text = filter.trim().toLowerCase();
        if (!text) return null;
        return savedProjects()
            .filter((project) =>
                `${project.name ?? ''} ${project.folder}`.toLowerCase().includes(text)
            )
            .sort(compare);
    });

    function count(folder: Folder): number {
        return folder.projects.length + folder.folders.reduce((sum, each) => sum + count(each), 0);
    }

    async function act(key: string, action: () => Promise<unknown>) {
        busy = key;
        error = null;
        try {
            await action();
            await refreshSaved();
            return true;
        } catch (failure) {
            error = errorMessage(failure);
            return false;
        } finally {
            busy = null;
        }
    }

    async function open(id: string) {
        busy = id;
        error = null;
        try {
            if (!isOpen(id)) await api.openSavedProject(id);
            await goto(`/projects/${id}`);
        } catch (failure) {
            error = errorMessage(failure);
        } finally {
            busy = null;
        }
    }

    async function remove(id: string, name: string) {
        const answer = await ask(
            'Delete saved project?',
            `“${name}” will be deleted from disk. This cannot be undone.`,
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer === 'delete') await act(id, () => api.deleteSavedProject(id));
    }

    const dimensionBadges = { one: '1D', two: '2D', three: '3D' } as const;
    const dimensionNames = {
        one: 'One-dimensional',
        two: 'Two-dimensional',
        three: 'Three-dimensional'
    } as const;

    async function finishRenaming(saved: SavedProject) {
        if (!renaming || renaming.id !== saved.id) return;
        const name = renaming.name.trim();
        if (!name || name === saved.name) {
            renaming = null;
            return;
        }
        if (await act(saved.id, () => api.renameSavedProject(saved.id, name))) renaming = null;
    }

    function move(id: string, folder: string) {
        void act(id, () => api.moveSavedProject(id, folder));
    }

    async function finishEditing() {
        if (!editing) return;
        const { from, path, parent } = editing;
        if (!path.trim() || path === from) {
            editing = null;
            return;
        }
        const done = await act(`folder:${from ?? ''}`, () =>
            from === null
                ? api.createFolder({ path: parent ? `${parent}/${path}` : path })
                : api.renameFolder({ from, to: path })
        );
        if (done) editing = null;
    }

    function toggle(path: string) {
        collapsed = collapsed.includes(path)
            ? collapsed.filter((each) => each !== path)
            : [...collapsed, path];
    }

    const parentOf = (path: string) => path.slice(0, Math.max(path.lastIndexOf('/'), 0));

    /** Whether a drop into `folder` would move what is dragged. */
    function takes(folder: string): boolean {
        if (draggedFolder !== null)
            return (
                folder !== draggedFolder &&
                !folder.startsWith(`${draggedFolder}/`) &&
                folder !== parentOf(draggedFolder)
            );
        const from = savedProjects().find((each) => each.id === dragged)?.folder;
        return from !== undefined && from !== folder;
    }

    function drop(event: DragEvent, folder: string) {
        event.preventDefault();
        event.stopPropagation();
        const [id, from] = [dragged, draggedFolder];
        const ok = takes(folder);
        dragged = draggedFolder = dropTarget = null;
        if (!ok) return;
        if (from !== null) {
            const name = from.slice(from.lastIndexOf('/') + 1);
            const to = folder ? `${folder}/${name}` : name;
            void act(`folder:${from}`, () => api.renameFolder({ from, to }));
        } else if (id) move(id, folder);
    }

    const dropZone = (folder: string) => ({
        ondragover: (event: DragEvent) => {
            if (dragged === null && draggedFolder === null) return;
            event.preventDefault();
            event.stopPropagation();
            // A drop that changes nothing has no target.
            dropTarget = takes(folder) ? folder : null;
        },
        ondragleave: () => {
            if (dropTarget === folder) dropTarget = null;
        },
        ondrop: (event: DragEvent) => drop(event, folder)
    });
</script>

{#snippet folderInput()}
    {#if editing}
        <form
            class="flex items-center gap-2 px-4 py-2"
            onsubmit={(event) => {
                event.preventDefault();
                void finishEditing();
            }}>
            <input
                class="control min-w-0 flex-1"
                bind:value={editing.path}
                use:focus
                placeholder={editing.from === null && editing.parent
                    ? 'patches'
                    : 'antennas/patches'}
                aria-label="Folder path"
                onkeydown={(event) => event.key === 'Escape' && (editing = null)} />
            <button type="submit" class="btn btn-secondary" disabled={busy !== null}>
                {editing.from === null ? 'Create' : 'Rename'}
            </button>
            <button type="button" class="btn btn-ghost" onclick={() => (editing = null)}>
                Cancel
            </button>
        </form>
    {/if}
{/snippet}

{#snippet projectRow(saved: SavedProject, showFolder: boolean)}
    {@const open_ = isOpen(saved.id)}
    <li
        class={['flex items-center gap-3 px-4 py-2', dragged === saved.id && 'opacity-40']}
        draggable={saved.name !== null && saved.name !== undefined}
        ondragstart={(event) => {
            dragged = saved.id;
            event.dataTransfer?.setData('text/plain', saved.id);
        }}
        ondragend={() => (dragged = draggedFolder = dropTarget = null)}>
        <!-- Lined up with the folders' icons, past where their chevrons sit. -->
        <span class="flex shrink-0 items-center gap-2">
            <span class="w-3"></span>
            {#if saved.name && saved.dimension}
                <span
                    class="text-muted w-6 rounded border border-current/30 text-center text-[10px] font-medium"
                    title="{dimensionNames[saved.dimension]} project">
                    {dimensionBadges[saved.dimension]}
                </span>
            {:else}
                <Icon icon={fileXIcon} class="text-danger size-4" />
            {/if}
        </span>
        <div class="min-w-0 flex-1">
            {#if renaming?.id === saved.id}
                <form
                    class="flex items-center gap-2"
                    onsubmit={(event) => {
                        event.preventDefault();
                        void finishRenaming(saved);
                    }}>
                    <input
                        class="control min-w-0 flex-1"
                        bind:value={renaming.name}
                        use:focus
                        aria-label="Project name"
                        onkeydown={(event) => event.key === 'Escape' && (renaming = null)} />
                    <button type="submit" class="btn btn-secondary" disabled={busy !== null}>
                        Rename
                    </button>
                    <button type="button" class="btn btn-ghost" onclick={() => (renaming = null)}>
                        Cancel
                    </button>
                </form>
            {:else}
                <div class="flex min-w-0 items-center gap-1">
                    <span class={['truncate', !saved.name && 'text-danger']}>
                        {saved.name ?? 'Unreadable project file'}
                    </span>
                    {#if saved.name}
                        <button
                            type="button"
                            class="text-faint hover:text-fg shrink-0 rounded p-0.5"
                            title="Rename"
                            aria-label="Rename {saved.name}"
                            onclick={() => (renaming = { id: saved.id, name: saved.name ?? '' })}>
                            <Icon icon={pencilIcon} class="size-3" />
                        </button>
                    {/if}
                </div>
            {/if}
            {#if saved.error}
                <div class="text-muted truncate text-xs" title={saved.error}>{saved.error}</div>
            {/if}
            <div class="text-faint truncate text-xs">
                {#if showFolder && saved.folder}{saved.folder} ·
                {/if}{#if saved.modified}<span title={formatDateTime(saved.modified)}>
                        saved {formatAgo(saved.modified, now())}
                    </span>{/if}{#if saved.created}
                    · created {formatDateTime(saved.created).slice(0, 10)}{/if}
            </div>
        </div>
        <select
            class="control w-32 text-xs"
            aria-label="Folder"
            title="Move to a folder"
            value={saved.folder}
            disabled={busy === saved.id}
            onchange={(event) => move(saved.id, event.currentTarget.value)}>
            <option value="">Top</option>
            {#each savedFolders() as path (path)}
                <option value={path}>{path}</option>
            {/each}
        </select>
        {#if saved.name}
            <button
                type="button"
                class="btn btn-secondary"
                disabled={busy === saved.id}
                onclick={() => open(saved.id)}>
                {open_ ? 'Show' : 'Open'}
            </button>
        {:else}
            <!-- Holds the button's place, so the columns line up. -->
            <span class="btn btn-secondary invisible" aria-hidden="true">Open</span>
        {/if}
        <button
            type="button"
            class="btn btn-danger"
            disabled={open_ || busy === saved.id}
            title={open_ ? 'Close the project to delete it' : undefined}
            onclick={() => remove(saved.id, saved.name ?? saved.id)}>
            Delete
        </button>
    </li>
{/snippet}

{#snippet folderBlock(folder: Folder)}
    {@const shut = collapsed.includes(folder.path)}
    {@const total = count(folder)}
    {@const adding = editing?.from === null && editing.parent === folder.path}
    <!-- The whole folder takes a drop, ringed as the geometry list rings a group. -->
    <li
        class={[dropTarget === folder.path && 'outline-accent outline -outline-offset-1']}
        {...dropZone(folder.path)}>
        {#if editing?.from === folder.path}
            {@render folderInput()}
        {:else}
            <div
                role="group"
                aria-label="Folder {folder.path}"
                class={[
                    'flex items-center gap-2 px-4 py-2',
                    dropTarget === folder.path ? 'bg-accent/10' : 'bg-inset/70',
                    draggedFolder !== null &&
                        (draggedFolder === folder.path ||
                            folder.path.startsWith(`${draggedFolder}/`)) &&
                        'opacity-40'
                ]}
                draggable="true"
                ondragstart={(event) => {
                    event.stopPropagation();
                    draggedFolder = folder.path;
                    event.dataTransfer?.setData('text/plain', folder.path);
                }}
                ondragend={() => (dragged = draggedFolder = dropTarget = null)}>
                <button
                    type="button"
                    class="flex min-w-0 flex-1 items-center gap-2 text-left font-medium"
                    aria-expanded={!shut}
                    onclick={() => toggle(folder.path)}>
                    <span class="text-muted w-3 text-xs">{shut ? '▸' : '▾'}</span>
                    <Icon
                        icon={shut ? folderIcon : folderOpenIcon}
                        class="text-accent size-4 shrink-0" />
                    <span class="truncate">{folder.name}</span>
                    <span class="text-faint text-xs font-normal">{total}</span>
                </button>
                <button
                    type="button"
                    class="btn btn-ghost btn-sm size-7 px-0"
                    title="New folder in {folder.name}"
                    aria-label="New folder in {folder.name}"
                    onclick={() => {
                        collapsed = collapsed.filter((each) => each !== folder.path);
                        editing = { from: null, path: '', parent: folder.path };
                    }}>
                    <Icon icon={folderPlusIcon} class="size-4" />
                </button>
                <button
                    type="button"
                    class="btn btn-ghost text-xs"
                    onclick={() =>
                        (editing = { from: folder.path, path: folder.path, parent: '' })}>
                    Rename
                </button>
                <button
                    type="button"
                    class="btn btn-ghost text-xs"
                    disabled={total > 0 || folder.folders.length > 0}
                    title={total > 0 || folder.folders.length > 0
                        ? 'Only an empty folder can be deleted'
                        : undefined}
                    onclick={() =>
                        act(`folder:${folder.path}`, () =>
                            api.deleteFolder({ path: folder.path })
                        )}>
                    Delete
                </button>
            </div>
        {/if}
        {#if !shut && (adding || folder.folders.length || folder.projects.length)}
            <!-- A folder's contents stand in from its header, behind a guide line. -->
            <div class="border-line border-t">
                <ul class="divide-line border-accent/40 ml-6 divide-y border-l-2">
                    {#if adding}
                        <li>{@render folderInput()}</li>
                    {/if}
                    {#each folder.folders as child (child.path)}
                        {@render folderBlock(child)}
                    {/each}
                    {#each folder.projects as saved (saved.id)}
                        {@render projectRow(saved, false)}
                    {/each}
                </ul>
            </div>
        {/if}
    </li>
{/snippet}

<section>
    <div class="flex flex-wrap items-center gap-2">
        <h2 class="eyebrow mr-auto">Saved</h2>
        <input
            class="control w-40 text-xs"
            type="search"
            placeholder="Filter"
            aria-label="Filter saved projects"
            bind:value={filter} />
        <select class="control text-xs" aria-label="Sort by" bind:value={sort}>
            <option value="name">By name</option>
            <option value="modified">Last saved first</option>
            <option value="created">Newest first</option>
        </select>
        <button
            type="button"
            class="btn btn-secondary text-xs"
            onclick={() => (editing = { from: null, path: '', parent: '' })}>
            New folder
        </button>
    </div>
    {#if error}
        <p class="text-danger mt-3 text-xs">{error}</p>
    {/if}
    {#if savedStatus().error}
        <p class="text-danger mt-3">{savedStatus().error}</p>
    {:else if !savedStatus().loaded}
        <p class="text-muted mt-3">Loading…</p>
    {:else if savedProjects().length === 0 && savedFolders().length === 0 && !editing}
        <p class="text-muted mt-3">Nothing saved yet.</p>
    {:else if matches}
        {#if matches.length === 0}
            <p class="text-muted mt-3">No saved project matches.</p>
        {:else}
            <ul class="divide-line border-line bg-raised mt-3 divide-y rounded-lg border">
                {#each matches as saved (saved.id)}
                    {@render projectRow(saved, true)}
                {/each}
            </ul>
        {/if}
    {:else}
        <!-- Folders and the projects outside them as two cards, a gap apart. -->
        <div
            class={[
                'mt-3 space-y-2 rounded-lg',
                dropTarget === '' && 'outline-accent outline outline-offset-2'
            ]}
            {...dropZone('')}>
            {#if (editing?.from === null && editing.parent === '') || tree.folders.length}
                <ul class="divide-line border-line bg-raised divide-y rounded-lg border">
                    {#if editing?.from === null && editing.parent === ''}
                        <li>{@render folderInput()}</li>
                    {/if}
                    {#each tree.folders as folder (folder.path)}
                        {@render folderBlock(folder)}
                    {/each}
                </ul>
            {/if}
            {#if tree.projects.length}
                <ul class="divide-line border-line bg-raised divide-y rounded-lg border">
                    {#each tree.projects as saved (saved.id)}
                        {@render projectRow(saved, false)}
                    {/each}
                </ul>
            {/if}
        </div>
    {/if}
</section>
