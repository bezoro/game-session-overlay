<script lang="ts">
    import { Channel, invoke } from "@tauri-apps/api/core";
    import { onMount, tick } from "svelte";
    import { ArrowLeft, Check, ChevronRight, CircleCheck, ClipboardList, Copy, Download, RefreshCw, RotateCcw, X } from "@lucide/svelte";

    type Track = "stable" | "testing";
    type Installation = { installed: boolean; channel: Track; canInstall: boolean };
    type Release = {
        channel: Track;
        version: string;
        size: number;
        notes: string;
        digest: string;
        relation: "current" | "newer" | "earlier";
    };
    const { token, demo, version, notify, ask }: {
        token: number;
        demo: boolean;
        version: string;
        notify: (message: string) => void;
        ask: (label: string, action: () => void, confirm: string, cancel: string, detail: string) => void;
    } = $props();
    const tracks = { stable: "Stable", testing: "Testing" } as const;
    let installation = $state<Installation>();
    let channel = $state<Track>("stable");
    let releases = $state<Release[]>();
    let selected = $state<Release>();
    let phase = $state<"idle" | "checking" | "downloading" | "cancelling" | "ready" | "installing">("idle");
    let error = $state("");
    let percent = $state(0);
    let region: HTMLElement;
    let request: number | undefined;
    let revision = 0;
    let alive = true;
    const size = (bytes: number) => (bytes / 1048576).toFixed(1) + " MiB";

    onMount(() => {
        if (!demo) {
            void invoke<Installation>("update_status").then(value => {
                if (!alive) return;
                installation = value;
                channel = value.channel;
            }).catch(e => { if (alive) error = String(e); });
        }
        return () => {
            alive = false;
            revision++;
            if (request !== undefined && phase !== "installing")
                void invoke("cancel_update", {token, request}).catch(() => {});
        };
    });

    let copyRequest = 0;
    async function copy(kind: "build info" | "diagnostics") {
        const task = ++copyRequest;
        const screen = revision;
        const current = () => alive && screen === revision && task === copyRequest &&
            !selected && document.hasFocus();
        try {
            const lines = ["Game Session Overlay", version];
            if (kind === "diagnostics") {
                if (demo) return;
                const recent = await invoke<string[]>("recent_diagnostics", { token });
                lines.push("Recent overlay events (UTC)", ...recent);
            }
            if (!current()) return;
            await navigator.clipboard.writeText(lines.join("\n"));
            if (current()) notify(kind === "diagnostics" ? "Diagnostics copied" : "Build info copied");
        } catch {
            if (current()) notify("Could not copy " + kind);
        }
    }

    function choose(next: Track) {
        if (channel === next) return;
        revision++;
        phase = "idle";
        channel = next;
        releases = undefined;
        error = "";
    }
    async function check() {
        if (!installation || phase !== "idle") return;
        const task = ++revision;
        phase = "checking";
        error = "";
        releases = undefined;
        try {
            const list = await invoke<Release[]>("update_catalog", {channel});
            if (task === revision) releases = list;
        } catch (e) {
            if (task === revision) error = String(e);
        } finally {
            if (task === revision) phase = "idle";
        }
    }
    async function moveTo(selector: string) {
        await tick();
        if (alive) region.querySelector<HTMLButtonElement>(selector)?.focus();
    }
    export function inDetails() { return !!selected; }
    export function busy() { return phase !== "idle" && phase !== "checking"; }

    // Normal directional navigation stops at the last action. Keep long
    // notes reachable on the D-pad, including at the largest interface scale.
    export function scrollNotes(key: string) {
        if (!selected?.notes || (key !== "ArrowDown" && key !== "ArrowUp")) return false;
        const main = region.closest("main");
        const last = region.querySelector("[data-list]");
        if (!main || !last || document.activeElement !== last) return false;
        const down = key === "ArrowDown";
        const above = last.getBoundingClientRect().top < main.getBoundingClientRect().top;
        // Once the button has scrolled above the viewport, geometric navigation
        // would mistake the breadcrumb for a row below it. Keep the end stable.
        if (down && main.scrollTop + main.clientHeight >= main.scrollHeight - 1) return above;
        if (!down && !above) return false;
        main.scrollBy({top: (down ? 1 : -1) * Math.round(main.clientHeight / 4), behavior: "instant"});
        return true;
    }
    function details(row: Release) {
        selected = row;
        error = "";
        region.closest("main")?.scrollTo({top: 0, behavior: "instant"});
        void moveTo("[data-action], [data-list]");
    }
    async function cancel() {
        if (phase !== "downloading" || request === undefined) return;
        phase = "cancelling";
        const task = revision;
        try {
            await invoke("cancel_update", {token, request});
            if (!alive || task !== revision) return;
            revision++;
            request = undefined;
            phase = "idle";
            void moveTo("[data-action]");
        } catch (e) {
            if (alive && task === revision) error = String(e);
        }
    }
    export function back(ancestor = false) {
        if (!selected) return false;
        if (phase === "downloading") {
            void cancel();
            return true;
        }
        if (phase === "installing" || phase === "cancelling") return true;
        if (request !== undefined) void invoke("cancel_update", {token,request}).catch(() => {});
        request = undefined;
        const index = releases?.findIndex(item => item.version === selected?.version);
        revision++;
        phase = "idle";
        selected = undefined;
        error = "";
        if (!ancestor) void moveTo('[data-release="' + index + '"]');
        return !ancestor;
    }
    async function download(row: Release) {
        if (!installation?.canInstall || phase !== "idle" || row.relation === "current") return;
        const task = ++revision;
        phase = "downloading";
        error = "";
        percent = 0;
        const progress = new Channel<number>(value => {
            if (task === revision) percent = value;
        });
        const id = progress.id;
        request = id;
        void moveTo("[data-action]");
        try {
            const selection = { channel, version: row.version, digest: row.digest };
            await invoke("download_update", {token, selection, progress});
            if (task !== revision || isCancelling()) {
                await invoke("cancel_update", {token, request: id});
                return;
            }
            phase = "ready";
        } catch (e) {
            if (task === revision && !isCancelling()) error = String(e);
        } finally {
            if (task === revision && phase !== "ready") {
                phase = "idle";
                request = undefined;
            }
            if (task === revision && !document.querySelector("dialog[open]"))
                void moveTo("[data-action]");
        }
    }
    function isCancelling() { return phase === "cancelling"; }

    function confirm(row: Release) {
        const rollback = row.relation === "earlier";
        ask((rollback ? "Restore " : "Install ") + "v" + row.version + "?", async () => {
            if (!alive || phase !== "ready" || request === undefined) return;
            phase = "installing";
            try {
                await invoke("install_update", {token, request});
            } catch (e) {
                if (!alive) return;
                phase = "idle";
                request = undefined;
                error = String(e);
                void moveTo("[data-action]");
            }
        }, "Restart overlay", "Cancel",
            (rollback ? "This replaces your current build with an earlier version. " : "") +
            "The overlay will restart hidden. Your game stays open.");
    }
</script>

<section class="versions" bind:this={region}>
    {#if selected}
        {@const row = selected}
        <h2>Release details</h2>
        <h3>{tracks[channel]} · {size(row.size)}</h3>
        <div class="version">v{row.version}</div>
        {#if row.relation === "current"}
            <p>This version is installed.</p>
        {:else if installation?.canInstall}
            {#if phase === "downloading" || phase === "cancelling"}
                <progress max="100" value={percent} aria-label="Download progress"></progress>
                <button class="row" data-action onclick={cancel} disabled={phase === "cancelling"}>
                    <X />{phase === "cancelling" ? "Cancelling…" : "Cancel download"}<small>{percent}%</small>
                </button>
            {:else if phase === "ready" || phase === "installing"}
                <p class="verified"><CircleCheck />Package verified</p>
                <button class="row" data-action disabled={phase === "installing"} onclick={() => confirm(row)}>
                    <RotateCcw />{phase === "installing" ? "Restarting…" : row.relation === "earlier" ? "Restore this version" : "Install update"}
                </button>
            {:else}
                <button class="row" data-action onclick={() => download(row)}>
                    <Download />Download {row.relation === "earlier" ? "earlier version" : "update"}
                </button>
            {/if}
        {:else}
            <p>{installation?.installed ? "Switch to standard mode to update." : "Install the native app to apply updates."}</p>
        {/if}
        {#if error}<p role="alert">{error}</p>{/if}
        <button class="row" data-list onclick={() => back()} disabled={phase === "installing" || phase === "cancelling" || phase === "downloading"}>
            <ArrowLeft />{phase === "ready" ? "Discard download" : "All releases"}
        </button>
        {#if row.notes}
            <h3>Release notes</h3>
            <p class="notes">{row.notes}</p>
        {/if}
    {:else}
        <h2>About</h2>
        <h3>Game Session Overlay</h3>
        <div class="version">{version || "Checking version…"}</div>
        <button class="row" disabled={!version} onclick={() => copy("build info")}>
            <Copy />Copy build info
        </button>
        {#if !demo}
            <button class="row" disabled={!version} onclick={() => copy("diagnostics")}>
                <ClipboardList />Copy diagnostics
            </button>
        {/if}
        <h3>Updates</h3>
        {#if demo}
            <p>Live updates are disabled in demo mode.</p>
        {:else if installation}
            <div class="pair tracks" role="group" aria-label="Release channel">
                {#each ["stable", "testing"] as name}
                    {@const track = name as Track}
                    <button aria-pressed={channel === track} onclick={() => choose(track)}>
                        {#if channel === track}<Check />{/if}{tracks[track]}
                    </button>
                {/each}
            </div>
            <button class="row" aria-disabled={phase === "checking"} onclick={check}>
                <RefreshCw />{phase === "checking" ? "Checking…" : "Check for updates"}
            </button>
            {#if !installation.installed}
                <p>Portable preview. You can browse releases here.</p>
            {:else if !installation.canInstall}
                <p>Switch to standard mode to install updates.</p>
            {/if}
            {#if releases}
                {#if releases.length}
                    <h3>{tracks[channel]} releases</h3>
                    {#each releases as row, i}
                        <button class="row release" data-release={i} onclick={() => details(row)}>
                            <span>v{row.version}<small>{row.relation === "current" ? "Installed" : row.relation === "newer" ? "Newer version" : "Earlier version"} · {size(row.size)}</small></span>
                            <ChevronRight />
                        </button>
                    {/each}
                {:else}
                    <p role="status">No {tracks[channel]} builds for the native app in the latest releases.</p>
                {/if}
            {/if}
        {:else if !error}
            <p>Reading installation…</p>
        {/if}
        {#if error}<p role="alert">{error}</p>{/if}
    {/if}
</section>

<style>
    .version, p {margin: .58em; overflow-wrap: anywhere;}
    .version {font-weight: 600;}
    p {font-size: .92em; line-height: 1.4;}
    .tracks {margin: .5em 0;}
    .tracks button[aria-pressed="true"] {color: var(--accent); background: color-mix(in srgb, var(--accent) 10%, transparent);}
    .release span {min-width: 0; overflow-wrap: anywhere; text-align: left;}
    .release small {display: block; margin-top: .25em;}
    .verified {display: flex; align-items: center; gap: .6em;}
    .notes {white-space: pre-line; user-select: text;}
    progress {width: 96%; margin: .55em 2%; accent-color: var(--accent);}
</style>
