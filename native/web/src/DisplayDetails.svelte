<script lang="ts">
    import { invoke } from "@tauri-apps/api/core";
    import { onMount, tick } from "svelte";
    import { Monitor, Check } from "@lucide/svelte";
    type Screen = {
        id: string;
        host: boolean;
        name: string;
        hz: number | null;
        hdr: "On" | "Off" | "Unsupported" | "Unknown";
    };
    const { demo }: { demo: boolean } = $props();
    let screens = $state<Screen[]>([]);
    let selected = $state<string>();
    let status = $state("Reading displays...");
    let root: HTMLElement;
    const current = $derived(
        screens.find((s) => (selected ? s.id === selected : s.host)),
    );
    const mode = $derived(current?.name.split(" \u00b7 ") ?? []);
    onMount(() => {
        let alive = true,
            timer: number;
        async function read() {
            const next: Screen[] = demo
                ? [
                      {
                          id: "tv",
                          host: true,
                          name: "Living room TV \u00b7 3840\u00d72160",
                          hz: 120,
                          hdr: "On",
                      },
                      {
                          id: "desk",
                          host: false,
                          name: "Desktop \u00b7 2560\u00d71440",
                          hz: 59.94,
                          hdr: "Unsupported",
                      },
                  ]
                : await invoke<Screen[]>("display_details").catch(() => []);
            if (!alive) return;
            const first = screens.length === 0;
            screens = next;
            status = next.length
                ? "Display disconnected. Select another display."
                : "No displays available.";
            await tick();
            if (
                alive &&
                first &&
                (!document.activeElement ||
                    document.activeElement === document.body)
            )
                root.querySelector("button")?.focus();
            if (alive && !demo) timer = window.setTimeout(read, 3000);
        }
        void read();
        return () => {
            alive = false;
            clearTimeout(timer);
        };
    });
</script>

<h2>Display details</h2>
<section bind:this={root}>
    {#each screens as screen}
        <button
            class="row"
            aria-pressed={screen === current}
            onclick={() => (selected = screen.id)}
        >
            <Monitor />{screen.name.split(" \u00b7 ")[0]}
            {#if screen.host}<small>Overlay</small>{/if}
            {#if screen === current}<Check />{/if}
        </button>
    {/each}
</section>
{#if current}
    <div class="box">
        <div class="row">Resolution<small>{mode.at(-1)}</small></div>
        <div class="row">
            Refresh rate<small>
                {current.hz ? Number(current.hz.toFixed(2)) + " Hz" : "Unknown"}
            </small>
        </div>
        <div class="row">Windows HDR<small>{current.hdr}</small></div>
    </div>
{:else}<p role="status">{status}</p>{/if}

<style>
    button[aria-pressed="true"] {
        color: var(--accent);
    }
    .box {
        margin-top: 1em;
    }
    .row {
        overflow-wrap: anywhere;
    }
</style>
