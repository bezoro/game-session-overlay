<script lang="ts">
    import { invoke } from "@tauri-apps/api/core";
    import {
        Camera,
        ChevronLeft,
        ChevronRight,
        Trash2,
        X,
    } from "@lucide/svelte";
    import { getAbortSignal, onDestroy, tick } from "svelte";
    import { listings, thumbnails, viewerImages } from "./previews";
    import { move } from "./navigation";
    type Photo = { folder: string; id: string; stamp: string | null };
    type Page = {
        photos: Photo[];
        album: string | null;
        total: number;
        status: string | null;
    };
    let {
        demo,
        capture,
        token,
        right,
        ask,
    }: {
        demo: boolean;
        capture: () => void;
        token: number;
        right: boolean;
        ask: (text: string, action: () => void) => void;
    } = $props();
    let all = $state(false),
        offset = $state(0),
        total = $state(0),
        index = $state(0),
        revision = $state(0);
    let page = $state<Page>(),
        status = $state("Loading screenshots…"),
        busy = $state(false);
    let viewer = $state(false),
        stage = $state<HTMLElement>(),
        grid = $state<HTMLElement>();
    const selected = $derived(page?.photos[index]);
    const album = $derived(page?.album?.replace(/ \[[a-f0-9]{16}\]$/, ""));
    const format = new Intl.DateTimeFormat("en", {
        month: "short",
        day: "numeric",
        year: "numeric",
        hour: "numeric",
        minute: "2-digit",
    });
    let alive = true;
    let demoPhotos = ["1797188400000", "1797184800000"].map((id) => ({
        id,
        folder: "Northwind",
        stamp: id,
    }));
    const pageSize = 12;
    let restore = false;
    async function focusPhoto() {
        await tick();
        if (!alive) return;
        if (viewer) stage?.querySelector("button")?.focus();
        else grid?.querySelectorAll("button")[index]?.focus();
    }
    $effect(() => {
        const args = { all, offset };
        const signal = getAbortSignal();
        void revision;
        let current = true,
            timer: number;
        async function read() {
            try {
                const result = demo
                    ? {
                          photos: demoPhotos,
                          album: "Northwind",
                          total: demoPhotos.length,
                          status: null,
                      }
                    : await listings.read(signal, () =>
                          invoke<Page>("gallery", args),
                      );
                if (!current) return;
                if (!result?.photos) throw new Error("Gallery unavailable");
                total = result.total;
                if (args.offset && args.offset >= result.total) {
                    offset =
                        Math.max(0, Math.ceil(result.total / pageSize) - 1) *
                        pageSize;
                    return;
                }
                page = result;
                index = Math.max(0, Math.min(index, result.photos.length - 1));
                status =
                    result.status === "Saving screenshot…"
                        ? result.status
                        : result.status?.startsWith("Capture failed")
                          ? result.status
                          : result.total && !result.photos.length
                            ? "Files unavailable"
                            : result.total
                              ? ""
                              : "No screenshots yet";
                if (!result.photos.length && viewer) void expand(false);
                if (restore) {
                    restore = false;
                    void focusPhoto();
                }
                if (result.status === "Saving screenshot…")
                    timer = window.setTimeout(read, 800);
            } catch {
                if (current) {
                    page = undefined;
                    total = 0;
                    status = "Gallery unavailable";
                    if (viewer) void expand(false);
                }
            }
        }
        void Promise.resolve().then(read);
        return () => {
            current = false;
            clearTimeout(timer);
        };
    });
    $effect.pre(() => {
        thumbnails.pause(viewer);
    });
    function preview(item: Photo) {
        if (demo) return Promise.resolve("/landscape.png");
        const args = { item, token };
        return thumbnails.read(getAbortSignal(), () =>
            invoke<string>("preview", args),
        );
    }
    function fullImage(item: Photo) {
        const signal = getAbortSignal();
        const args = { item, token };
        return viewerImages.read(signal, async () => {
            const bytes = await invoke<ArrayBuffer>("view_screenshot", args);
            signal.throwIfAborted();
            const bitmap = await createImageBitmap(
                new Blob([bytes], { type: "image/png" }),
            );
            if (signal.aborted) {
                bitmap.close();
                signal.throwIfAborted();
            }
            // The selection can change between decoding and mounting the canvas.
            signal.addEventListener("abort", () => bitmap.close(), {
                once: true,
            });
            return bitmap;
        });
    }
    function paint(canvas: HTMLCanvasElement, bitmap: ImageBitmap) {
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        const renderer = canvas.getContext("bitmaprenderer");
        if (renderer) renderer.transferFromImageBitmap(bitmap);
        else {
            canvas.getContext("2d")!.drawImage(bitmap, 0, 0);
            bitmap.close();
        }
        return {
            destroy() {
                canvas.width = canvas.height = 0;
            },
        };
    }
    function step(delta: number) {
        // A page change clears the old thumbnails, not the current position.
        // Count every bumper press, including during a slow directory read.
        if (!total || busy) return;
        const next = (offset + index + delta + total) % total;
        const start = next - (next % pageSize);
        index = next - start;
        if (start !== offset) {
            restore = true;
            page = undefined;
            offset = start;
        } else if (!viewer) void focusPhoto();
    }
    function resize(expanded: boolean) {
        return demo
            ? Promise.resolve()
            : invoke("viewer_bounds", { expanded, token, right });
    }
    async function expand(value: boolean) {
        if (value === viewer || busy) return;
        try {
            await resize(value);
            if (!alive) {
                if (value) void resize(false).catch(() => {});
                return;
            }
            viewer = value;
            await focusPhoto();
        } catch {
            status = "Display unavailable";
        }
    }
    onDestroy(() => {
        alive = false;
        if (viewer) void resize(false).catch(() => {});
    });
    export function handleKey(key: string) {
        if (!viewer) return false;
        if (busy) return true;
        if (key === "Escape") void expand(false);
        else if (key === "PageUp" || key === "PageDown")
            step(key === "PageUp" ? -1 : 1);
        else if (key.startsWith("Arrow")) stage && move(stage, key);
        else if (key === "Enter")
            (document.activeElement as HTMLElement)?.click();
        return true;
    }
    function remove(item: Photo) {
        ask("Move this screenshot to the Recycle Bin?", async () => {
            if (!alive || busy || selected !== item) return;
            busy = true;
            try {
                if (demo)
                    demoPhotos = demoPhotos.filter((p) => p.id !== item.id);
                else await invoke("recycle", { item, token });
                if (alive) {
                    restore = true;
                    revision++;
                }
            } catch {
                status = "Could not recycle this screenshot.";
            } finally {
                busy = false;
            }
        });
    }
</script>

<h2>Screenshots</h2>
<button class="row" onclick={capture}><Camera />Capture this display</button>
{#if album}
    <div class="pair filters">
        <button
            aria-pressed={!all}
            onclick={() => {
                all = false;
                offset = index = 0;
            }}
        >
            {album}
        </button>
        <button
            aria-pressed={all}
            onclick={() => {
                all = true;
                offset = index = 0;
            }}
        >
            All screenshots
        </button>
    </div>
{:else}<h3>All screenshots</h3>{/if}
{#if status && !viewer}<p role="status">{status}</p>{/if}
<div class="photos" bind:this={grid}>
    {#each page?.photos ?? [] as item, i (item.folder + item.id + item.stamp)}
        <button
            aria-label={"Open screenshot " + (offset + i + 1)}
            class:chosen={index === i}
            onfocus={() => (index = i)}
            onclick={() => {
                index = i;
                void expand(true);
            }}
        >
            {#if item.stamp === null}Unavailable
            {:else}
                {#await preview(item)}…{:then image}
                    <img
                        src={image}
                        alt={i === 0 ? "Screenshot preview" : ""}
                    />
                {:catch}Unavailable{/await}
            {/if}
        </button>
    {/each}
</div>
{#snippet controls()}
    {#if selected}
        <div class="caption" aria-live="polite">
            {format.format(Number(selected.id))}<span>
                {offset + index + 1} / {page?.total}
            </span>
        </div>
        <div class="pair controls">
            <button
                disabled={busy || (page?.total ?? 0) < 2}
                onclick={() => step(-1)}
            >
                <ChevronLeft />Newer
            </button>
            <button
                disabled={busy || (page?.total ?? 0) < 2}
                onclick={() => step(1)}
            >
                Older<ChevronRight />
            </button>
            <button
                disabled={busy || selected.stamp === null}
                aria-label="Move to Recycle Bin"
                onclick={() => remove(selected!)}
            >
                <Trash2 />
            </button>
        </div>
    {/if}
{/snippet}
{#if viewer}
    <section class="viewer" bind:this={stage} aria-label="Screenshot viewer">
        <button onclick={() => expand(false)}><X />Back</button>
        <div class="picture">
            {#if selected}
                {#key selected.folder + selected.id + selected.stamp}
                    {#if selected.stamp === null}Preview unavailable
                    {:else if demo}
                        <img src="/landscape.png" alt="Full screenshot" />
                    {:else}
                        {#await fullImage(selected)}Loading…{:then bitmap}
                            <div
                                class="surface"
                                role="img"
                                aria-label="Full screenshot"
                            >
                                <canvas use:paint={bitmap}></canvas>
                            </div>
                        {:catch}Preview unavailable{/await}
                    {/if}
                {/key}
            {:else if total}
                Loading {offset + index + 1} / {total}…
            {/if}
        </div>
        {#if status}<p role="status">{status}</p>{/if}
        {@render controls()}
    </section>
{:else}
    {@render controls()}
{/if}

<style>
    .filters {
        margin: 0.6em 0;
    }
    .filters button {
        font-size: 0.9em;
        overflow-wrap: anywhere;
    }
    .filters [aria-pressed="true"] {
        color: var(--accent);
        background: #ffffff10;
    }
    .photos {
        display: grid;
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 0.4em;
        margin: 0.6em 0;
    }
    .photos button {
        padding: 0;
        overflow: hidden;
        aspect-ratio: 16/9;
        background: #0006;
        font-size: 0.8em;
    }
    .photos .chosen {
        box-shadow: inset 0 0 0 0.12em var(--accent);
    }
    .chosen img {
        padding: 0.15em;
    }
    canvas {
        display: block;
    }
    .surface,
    img,
    canvas {
        min-width: 0;
        width: 100%;
        height: 100%;
        object-fit: contain;
        min-height: 0;
    }
    .caption {
        display: flex;
        justify-content: space-between;
        opacity: 0.8;
        font-size: 0.85em;
        margin: 0.8em 0.5em;
    }
    .controls button:last-child {
        flex: 0 0 3em;
        color: #ff978f;
    }
    .viewer {
        position: fixed;
        inset: 0;
        background: #08080b;
        z-index: 8;
        display: flex;
        flex-direction: column;
        padding: 0.5em;
    }
    .viewer > button {
        align-self: start;
    }
    .picture {
        flex: 1;
        display: grid;
        place-items: center;
        min-height: 0;
        grid-template-columns: minmax(0, 1fr);
        grid-template-rows: minmax(0, 1fr);
    }
    .viewer .controls,
    .viewer .caption {
        align-self: center;
        width: min(30em, 95%);
    }
</style>
