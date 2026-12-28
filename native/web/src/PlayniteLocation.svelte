<script module lang="ts">
    export type Installation = { folder: string; stamp: string };
    const key = "playnite.location.v1";
    export function readLocation(): Installation | null {
        try {
            const saved = JSON.parse(localStorage.getItem(key) ?? "null");
            if (
                typeof saved?.folder === "string" &&
                typeof saved?.stamp === "string"
            )
                return { folder: saved.folder, stamp: saved.stamp };
        } catch {
            /* An unreadable setting must not prevent opening the overlay. */
        }
        return null;
    }
</script>

<script lang="ts">
    import { invoke } from "@tauri-apps/api/core";
    import {
        Check,
        ChevronRight,
        Folder,
        FolderOpen,
        FolderUp,
        HardDrive,
        RefreshCw,
    } from "@lucide/svelte";
    import { onDestroy, tick } from "svelte";
    import Brand from "./Brand.svelte";
    import { focusFirst } from "./navigation";

    type Listing = {
        folders: string[];
        installation: Installation | null;
        truncated: boolean;
    };
    let {
        token,
        demo,
        elevated,
        selected,
        save,
        ask,
    }: {
        token: number;
        demo: boolean;
        elevated: boolean | null;
        selected: Installation | null;
        save: (value: Installation | null) => void;
        ask: (
            title: string,
            action: () => void,
            accept: string,
            decline: string,
            description: string,
        ) => void;
    } = $props();

    const pageSize = 12;
    type FolderView = { path: string | null; start: number; focus?: string };
    let trail = $state<FolderView[]>([]);
    let current = $derived(trail.at(-1));
    let listing = $state<Listing>();
    let pending = $state(false);
    let error = $state("");
    let section: HTMLElement;
    let revision = 0;
    onDestroy(() => {
        revision++;
    });

    async function inspect(folder: string | null): Promise<Listing> {
        if (!demo)
            return invoke<Listing>("playnite_folders", { folder, token });
        const found = folder === "D:\\Games\\Playnite";
        return {
            folders: !folder
                ? ["C:\\", "D:\\"]
                : found
                  ? ["Extensions", "Themes"]
                  : folder === "D:\\Games"
                    ? ["Playnite"]
                    : ["Games"],
            installation: found ? { folder, stamp: "demo" } : null,
            truncated: false,
        };
    }

    async function focusEntry(id: number, name?: string) {
        await tick();
        if (id !== revision) return;
        const entries = [
            ...section.querySelectorAll<HTMLButtonElement>("[data-entry]"),
        ];
        const next =
            entries.find((b) => b.dataset.entry === name) ??
            section.querySelector<HTMLButtonElement>("[data-use]") ??
            entries[0] ??
            section.querySelector<HTMLButtonElement>("button");
        if (next) {
            const main = section.closest("main");
            if (main) main.scrollTop = 0;
            next.focus();
        }
    }

    async function read() {
        const id = ++revision;
        listing = undefined;
        error = "";
        const folder = current;
        if (!folder) {
            pending = false;
            await focusFirst();
            return;
        }
        pending = true;
        try {
            const next = await inspect(folder.path);
            if (id !== revision) return;
            listing = next;
            if (folder.start >= next.folders.length) folder.start = 0;
        } catch (e) {
            if (id === revision) error = String(e);
        } finally {
            if (id === revision) {
                pending = false;
                void focusEntry(id, folder.focus);
            }
        }
    }

    function enter(name?: string) {
        if (current) current.focus = name;
        const parent = current?.path;
        const path = parent
            ? parent + (parent.endsWith("\\") ? "" : "\\") + name
            : (name ?? null);
        trail.push({ path, start: 0 });
        void read();
    }
    function turn(delta: number) {
        if (!current) return;
        current.start += pageSize * delta;
        void focusEntry(revision);
    }
    export function back(ancestor = false) {
        if (ancestor || !current) return false;
        trail.pop();
        void read();
        return true;
    }

    async function apply(chosen: Installation | null) {
        const id = ++revision;
        pending = true;
        error = "";
        try {
            if (chosen) {
                listing = undefined;
                const fresh = await inspect(chosen.folder);
                if (id !== revision) return;
                listing = fresh;
                if (
                    fresh.installation?.stamp !== chosen.stamp ||
                    fresh.installation.folder !== chosen.folder
                )
                    throw Error(
                        "Playnite changed. Choose the installation again.",
                    );
            }
            if (!demo) {
                if (chosen) localStorage.setItem(key, JSON.stringify(chosen));
                else localStorage.removeItem(key);
            }
            save(chosen);
        } catch (e) {
            if (id === revision) error = String(e);
        } finally {
            if (id === revision) {
                pending = false;
                void focusEntry(id);
            }
        }
    }
</script>

<section bind:this={section}>
    <h2>Playnite location</h2>
    {#if !current}
        <div class="box">
            <div class="label">
                <Brand name="playnite" />{selected
                    ? "Custom location"
                    : "Automatic"}<Check />
            </div>
            <p>
                {selected?.folder ??
                    "Switch to Playnite Fullscreen if it is open, or find it in the default folders."}
            </p>
        </div>
        <p>Used by all profiles.</p>
        {#if !demo && elevated !== false}
            <p role="status">Choose a folder in a standard session.</p>
        {:else}
            <button class="row" onclick={() => enter()}>
                <FolderOpen />Browse folders<ChevronRight />
            </button>
        {/if}
        {#if selected}
            <button class="row" onclick={() => apply(null)}>
                <RefreshCw />Use automatic detection
            </button>
        {/if}
    {:else}
        <button class="row" onclick={() => back()}>
            <FolderUp />{current.path ? "Up one level" : "Location settings"}
        </button>
        {#if current.path}<p class="path">{current.path}</p>{:else}<h3>
                Local drives
            </h3>{/if}
        {#if pending}
            <p role="status">Checking folder…</p>
        {:else if listing}
            {@const pick = listing.installation}
            {#if pick}
                <button
                    class="row use"
                    data-use
                    onclick={() =>
                        ask(
                            "Use this Playnite installation?",
                            () => apply(pick),
                            "Use folder",
                            "Cancel",
                            pick.folder,
                        )}
                >
                    <Brand name="playnite" />Use this folder<Check />
                </button>
            {:else if current.path && !listing.folders.length}
                <p>No Playnite installation or subfolders here.</p>
            {/if}
            {#each listing.folders.slice(current.start, current.start + pageSize) as name (name)}
                <button
                    class="row folder"
                    data-entry={name}
                    onclick={() => enter(name)}
                >
                    {#if current.path}<Folder />{:else}<HardDrive />{/if}
                    <span>{name}</span><ChevronRight />
                </button>
            {/each}
            {#if listing.folders.length > pageSize}
                <div class="pair">
                    <button disabled={!current.start} onclick={() => turn(-1)}>
                        Previous
                    </button>
                    <span>
                        {current.start / pageSize + 1} / {Math.ceil(
                            listing.folders.length / pageSize,
                        )}
                    </span>
                    <button
                        disabled={current.start + pageSize >=
                            listing.folders.length}
                        onclick={() => turn(1)}
                    >
                        Next
                    </button>
                </div>
            {/if}
            {#if listing.truncated}<p>Showing the first 4,096 folders.</p>{/if}
        {/if}
    {/if}
    {#if error}
        <p role="alert">{error}</p>
        {#if current}<button class="row" onclick={read}>
                <RefreshCw />Try again
            </button>{/if}
    {/if}
</section>

<style>
    .label {
        display: flex;
        align-items: center;
        gap: 0.65em;
        font-weight: 600;
    }
    .label :global(svg:last-child) {
        margin-left: auto;
        color: var(--accent);
    }
    .box p,
    .path,
    .folder span {
        overflow-wrap: anywhere;
        text-align: left;
        unicode-bidi: isolate;
    }
    .box p,
    .path {
        font-size: 0.9em;
        opacity: 0.86;
    }
    .box p {
        margin: 0.5em 0 0;
    }
    .use {
        color: var(--accent);
    }
</style>
