<script lang="ts">
    import { Channel, invoke } from "@tauri-apps/api/core";
    import { onMount, tick } from "svelte";
    import { Monitor, Check, Sun, RotateCcw } from "@lucide/svelte";
    type Screen = {
        id: string;
        host: boolean;
        name: string;
        resolution: string | null;
        hz: number | null;
        hdr: "On" | "Off" | "Unsupported" | "Unknown";
        route: string | null;
        writable: boolean;
    };
    const {
        demo,
        token,
        ask,
    }: {
        demo: boolean;
        token: number;
        ask: (
            text: string,
            action: () => void,
            accept: string,
            decline: string,
            description: string,
        ) => void;
    } = $props();
    let screens = $state<Screen[]>([]);
    let selected = $state<string>();
    let status = $state("Reading displays...");
    let root: HTMLElement;
    let testing = $state<Screen>();
    let notice = $state("");
    let seconds = $state(0);
    let finishing = $state(false);
    let request: number | undefined;
    let alive = false;
    let refreshTimer: number, countdown: number;
    let revision = 0;
    const current = $derived(
        screens.find((s) => (selected ? s.id === selected : s.host)),
    );
    let example = $state<Screen[]>([
        {
            id: "tv",
            host: true,
            name: "Living room TV",
            resolution: "3840×2160",
            hz: 120,
            hdr: "On",
            route: "tv",
            writable: true,
        },
        {
            id: "desk",
            host: false,
            name: "Desktop",
            resolution: "2560×1440",
            hz: 59.94,
            hdr: "Unsupported",
            route: null,
            writable: false,
        },
    ]);

    async function read() {
        const version = ++revision;
        clearTimeout(refreshTimer);
        const next = demo
            ? example
            : await invoke<Screen[]>("display_details").catch(() => []);
        if (!alive || version !== revision) return;
        screens = next;
        status = next.length
            ? "Display disconnected. Select another display."
            : "No displays available.";
        await tick();
        if (!alive || version !== revision) return;
        if (document.activeElement === document.body)
            (
                root.querySelector<HTMLButtonElement>(
                    "button[aria-pressed=true]",
                ) ?? root.querySelector("button")
            )?.focus();
        if (!demo) refreshTimer = window.setTimeout(read, 3000);
    }

    function propose(screen: Screen) {
        const enable = screen.hdr === "Off";
        ask(
            (enable ? "Turn HDR on" : "Turn HDR off") + " for " + screen.name + "?",
            () => {
                if (
                    !alive ||
                    testing ||
                    !current?.writable ||
                    current.route !== screen.route ||
                    current.hdr !== screen.hdr
                ) {
                    notice = "Display changed. Check the current HDR setting.";
                    return;
                }
                void preview(screen, enable);
            },
            "Try change",
            "Cancel",
            "The display may briefly go dark. Keep the new setting within 15 seconds or Windows HDR will be restored.",
        );
    }

    function ready(duration: number) {
        if (!alive || !testing || finishing) return;
        seconds = duration;
        const end = performance.now() + duration * 1000;
        countdown = window.setInterval(() => {
            seconds = Math.max(0, Math.ceil((end - performance.now()) / 1000));
            if (!seconds) answer(false);
        }, 200);
        void tick().then(() => {
            if (alive && testing)
                root.querySelector<HTMLButtonElement>(".revert")?.focus();
        });
    }

    async function preview(screen: Screen, enabled: boolean) {
        clearTimeout(refreshTimer);
        revision++;
        selected = screen.id;
        testing = screen;
        finishing = false;
        notice = "";
        if (demo) {
            ready(15);
            return;
        }
        try {
            const channel = new Channel<number>(ready);
            request = channel.id;
            const kept = await invoke<boolean>("preview_hdr", {
                token,
                route: screen.route,
                enabled,
                ready: channel,
            });
            finish(
                kept ? "HDR setting kept." : "Previous HDR setting restored.",
            );
        } catch (error) {
            finish(String(error));
        }
    }

    function finish(result: string) {
        clearInterval(countdown);
        request = undefined;
        if (!alive) return;
        seconds = 0;
        testing = undefined;
        notice = result;
        void read();
    }

    function answer(keep: boolean) {
        if (finishing || !testing) return;
        finishing = true;
        clearInterval(countdown);
        if (demo) {
            if (keep) example[0].hdr = testing.hdr === "On" ? "Off" : "On";
            finish(
                keep ? "HDR setting kept." : "Previous HDR setting restored.",
            );
        } else if (request !== undefined) {
            void invoke("answer_hdr", { token, request, keep }).catch(() => {
                if (alive && testing)
                    notice = "Could not confirm. Waiting for recovery.";
            });
        }
    }

    onMount(() => {
        alive = true;
        void read();
        return () => {
            alive = false;
            clearTimeout(refreshTimer);
            clearInterval(countdown);
            answer(false);
        };
    });
</script>

<h2>Display details</h2>
<section bind:this={root}>
    {#if testing}
        <div class="box">
            <strong>{testing.name}</strong>
            {#if finishing}
                <p role="status">Checking Windows HDR…</p>
            {:else if seconds}
                <h3>Keep HDR {testing.hdr === "On" ? "off" : "on"}?</h3>
                <p>Restoring the previous setting in {seconds}s.</p>
                <div class="pair">
                    <button class="revert" onclick={() => answer(false)}>
                        <RotateCcw />Revert
                    </button>
                    <button onclick={() => answer(true)}><Check />Keep</button>
                </div>
            {:else}
                <p role="status">Switching Windows HDR…</p>
            {/if}
        </div>
    {:else}
        {#each screens as screen}
            <button
                class="row"
                aria-pressed={screen === current}
                onclick={() => {
                    selected = screen.id;
                    notice = "";
                }}
            >
                <Monitor />{screen.name}
                {#if screen.host}<small>Overlay</small>{/if}
                {#if screen === current}<Check />{/if}
            </button>
        {/each}
        {#if current}
            {@const screen = current}
            <div class="box">
                <div class="row">Resolution<small>{screen.resolution ?? "Unknown"}</small></div>
                <div class="row">
                    Refresh rate<small>
                        {current.hz
                            ? Number(current.hz.toFixed(2)) + " Hz"
                            : "Unknown"}
                    </small>
                </div>
                <div class="row">Windows HDR<small>{current.hdr}</small></div>
            </div>
            {#if screen.writable && screen.route && (screen.hdr === "On" || screen.hdr === "Off")}
                <button class="row switch-hdr" onclick={() => propose(screen)}>
                    <Sun />Turn HDR {screen.hdr === "On" ? "off" : "on"}
                </button>
            {:else if screen.hdr !== "Unsupported"}
                <p>
                    Windows cannot confirm a safe HDR change for this display.
                </p>
            {/if}
        {:else}<p role="status">{status}</p>{/if}
    {/if}
    {#if notice}<p role="status">{notice}</p>{/if}
</section>

<style>
    button[aria-pressed="true"],
    .switch-hdr {
        color: var(--accent);
    }
    .box,
    .switch-hdr {
        margin-top: 0.75em;
    }
    .switch-hdr {
        background: #fff1;
    }
    .row,
    strong {
        overflow-wrap: anywhere;
    }
    p {
        font-size: 0.94em;
        line-height: 1.4;
    }
</style>
