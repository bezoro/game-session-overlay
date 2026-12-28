<script lang="ts">
    import { invoke } from "@tauri-apps/api/core";
    import { getAbortSignal } from "svelte";
    import { thumbnails, viewerImages, type Photo } from "./previews";

    let {
        item,
        token,
        size,
    }: {
        item: Photo;
        token: number;
        size: "thumbnail" | "viewer";
    } = $props();
    let surface: HTMLCanvasElement;
    let status = $state("");

    // Keep encoded bytes and decoded bitmaps out of reactive state. Only the
    // current canvas owns pixels, and only while its page is mounted.
    $effect(() => {
        const signal = getAbortSignal();
        const canvas = surface;
        const args = { item, token, size };
        const small = size === "thumbnail";
        const failed = small ? "Unavailable" : "Preview unavailable";
        if (item.stamp === null) {
            status = failed;
            return;
        }
        status = small ? "…" : "Loading…";
        const queue = small ? thumbnails : viewerImages;
        void queue
            .read(signal, async () => {
                const bytes = await invoke<ArrayBuffer>("preview", args);
                signal.throwIfAborted();
                const bitmap = await createImageBitmap(
                    new Blob([bytes], { type: "image/png" }),
                );
                try {
                    signal.throwIfAborted();
                    canvas.width = bitmap.width;
                    canvas.height = bitmap.height;
                    const renderer = canvas.getContext("bitmaprenderer");
                    if (renderer) renderer.transferFromImageBitmap(bitmap);
                    else canvas.getContext("2d")!.drawImage(bitmap, 0, 0);
                    status = "";
                } finally {
                    bitmap.close();
                }
            })
            .catch(() => {
                if (!signal.aborted) status = failed;
            });
        return () => {
            canvas.width = canvas.height = 0;
        };
    });
</script>

{#if status}{status}{/if}
<div
    role="img"
    aria-label={size === "thumbnail" ? "Screenshot preview" : "Full screenshot"}
    hidden={!!status}
>
    <canvas bind:this={surface} width="0" height="0"></canvas>
</div>

<style>
    div,
    canvas {
        min-width: 0;
        min-height: 0;
        width: 100%;
        height: 100%;
    }
    canvas {
        display: block;
        object-fit: contain;
    }
</style>
