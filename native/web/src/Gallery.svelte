<script lang="ts">
    import { invoke } from "@tauri-apps/api/core";
    import { Camera, ChevronLeft, ChevronRight } from "@lucide/svelte";
    let {demo, capture}: {demo: boolean; capture: () => void} = $props();
    let ids = $state<string[]>([]);
    let index = $state(0);
    let status = $state("Loading screenshots…");
    let image = $state("");
    let error = $state("");
    const selected = $derived(ids[index]);
    const format = new Intl.DateTimeFormat("en", {month:"short",day:"numeric",year:"numeric",hour:"numeric",minute:"2-digit"});
    $effect(() => {
        let active = true;
        let timer: number;
        async function load() {
            try {
                const [items, last] = demo
                    ? [["1797188400000","1797184800000"], null] as const
                    : await invoke<[string[],string|null]>("gallery");
                if (!active) return;
                ids = [...items];
                status = last || (items.length ? "" : "No screenshots yet");
                if (last === "Saving screenshot…") timer = window.setTimeout(load, 800);
            } catch { if (active) status = "Gallery unavailable"; }
        }
        void load();
        return () => {active = false; clearTimeout(timer);};
    });
    $effect(() => {
        let active = true;
        const id = selected;
        image = "";
        error = "";
        if (id) {
            if (demo) image = "/landscape.png";
            else invoke<string>("preview",{id}).then(src => {
                if (active) image = src;
            }).catch(() => {if (active) error = "Preview unavailable";});
        }
        return () => {active = false;};
    });
</script>

<h2>Screenshots</h2>
<button class="row" onclick={capture}><Camera />Capture this display</button>
<p>The panel hides before capture. Images are saved in Pictures / Game Session Overlay.</p>
<h3>Gallery</h3>
{#if status}<p role="status">{status}</p>{/if}
{#if selected}
    <div class="photo">
        {#if image && !error}
            <img src={image} alt="Screenshot preview" onerror={() => error = "Preview unavailable"} />
        {:else}{error || "Loading preview…"}{/if}
    </div>
    <div class="caption" aria-live="polite">
        {format.format(Number(selected))}<span>{index+1} / {ids.length}</span>
    </div>
    {#if ids.length > 1}
        <div class="pair">
            <button onclick={() => index = (index + ids.length - 1) % ids.length}><ChevronLeft />Newer</button>
            <button onclick={() => index = (index + 1) % ids.length}>Older<ChevronRight /></button>
        </div>
    {/if}
{/if}

<style>
    p,.caption { opacity:.78; font-size:.9em; line-height:1.4; margin:.5em .6em 1em; }
    .photo { display:grid; place-items:center; aspect-ratio:16/9; background:#0005; border-radius:.7em; overflow:hidden; }
    img { width:100%; height:100%; object-fit:contain; min-height:0; }
    .caption { display:flex; justify-content:space-between; }
    span { font-variant-numeric:tabular-nums; }
</style>
