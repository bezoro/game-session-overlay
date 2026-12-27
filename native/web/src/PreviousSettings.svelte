<script lang="ts">
    import { onMount, tick } from "svelte";
    import { Download, RotateCcw, Check, Monitor } from "@lucide/svelte";
    import { focusFirst } from "./navigation";
    import {
        previousSettings,
        planImport,
        applyImport,
        finishImport,
        hasBackup,
        type Preferences,
    } from "./legacy";
    let {
        demo,
        current,
        ask,
        refresh,
    }: {
        demo: boolean;
        current: Preferences;
        ask: (
            title: string,
            action: () => void,
            accept: string,
            decline: string,
            details: string,
        ) => void;
        refresh: () => void;
    } = $props();
    let saved = $state(hasBackup());
    let previous = $state<Awaited<ReturnType<typeof previousSettings>>>();
    let plan = $derived(previous && planImport(previous, current));
    let message = $state("");
    let alive = true;
    let expanded = $state("");

    async function first() {
        await tick();
        if (!alive) return;
        document.querySelector("main")?.scrollTo(0, 0);
        await focusFirst();
    }
    async function read() {
        message = "";
        try {
            const result = await previousSettings(demo);
            if (alive) previous = result;
        } catch (error) {
            if (alive) message = String(error);
        }
        if (alive) void first();
    }
    onMount(() => {
        if (!saved) void read();
        return () => {
            alive = false;
        };
    });
    function commit(action: "import" | "restore" | "keep") {
        if (!alive) return;
        try {
            if (action === "import" && plan) applyImport(plan.next);
            else if (action !== "import") finishImport(action === "restore");
            else return;
            if (action !== "keep") refresh();
            saved = hasBackup();
            previous = undefined;
            message =
                action === "import"
                    ? "Settings copied. Your current profile is still active."
                    : action === "restore"
                      ? "Previous preferences restored."
                      : "Imported settings kept.";
        } catch {
            saved = hasBackup();
            message =
                "Could not save preferences. Check storage and try again.";
        }
        void first();
    }
</script>

<h2>Previous settings</h2>
{#if message}
    <p role="status">{message}</p>
{/if}
{#if saved}
    <h3>Import backup</h3>
    <p>
        You can restore your profiles and preferences from before the import,
        even after a restart.
    </p>
    <button
        class="row"
        onclick={() =>
            ask(
                "Restore the backup?",
                () => commit("restore"),
                "Restore",
                "Cancel",
                "This replaces your profiles, controller activation, deadzone, hold time and sound preferences, including any edits since import.",
            )}
    >
        <RotateCcw />Restore backup
    </button>
    <button
        class="row"
        onclick={() =>
            ask(
                "Remove the backup?",
                () => commit("keep"),
                "Keep settings",
                "Cancel",
                "Your imported settings will stay in place. You will lose the option to undo this import.",
            )}
    >
        <Check />Keep settings and remove backup
    </button>
{:else if plan}
    <p>
        Import copies alongside your profiles. The original files stay
        unchanged.
    </p>
    <h3>Profiles to add</h3>
    {#each plan.copies as p}
        <button
            class="row copy"
            aria-expanded={expanded === p.name}
            onclick={() => (expanded = expanded === p.name ? "" : p.name)}
        >
            <Monitor /><strong>{p.name}</strong><small>
                {p.side} · {p.scale}%
            </small>
        </button>
        {#if expanded === p.name}
            <p>{p.quick?.join(" · ") || "No quick actions"}</p>
            {#if p.output}<p>{p.output.name} · {p.output.volume}%</p>{/if}
        {/if}
    {/each}
    <h3>Shared preferences</h3>
    <div>
        <span>Controller shortcut</span><strong>
            {{ guide: "Guide", chord: "View + Menu", off: "Off" }[
                plan.next.activation
            ]}
        </strong>
    </div>
    <div>
        <span>Maximum hold</span><strong>{plan.next.holdMs / 1000} s</strong>
    </div>
    <div>
        <span>Stick deadzone</span><strong>
            {Math.round((plan.next.deadzone / 32767) * 100)}%
        </strong>
    </div>
    <div>
        <span>Navigation sounds</span><strong>
            {plan.next.sounds.enabled ? "On" : "Off"}
        </strong>
    </div>
    {#if plan.next.activation === "off"}<p>
            Open with Ctrl + Alt + F10 or the tray icon.
        </p>{/if}
    <p>
        Choose displays again in Guide display. Windows audio and startup stay
        unchanged.
    </p>
    <button
        class="row primary"
        onclick={() =>
            ask(
                "Import these settings?",
                () => commit("import"),
                "Import",
                "Cancel",
                "Your current profile stays active. A backup lets you undo the import here.",
            )}
    >
        <Download />Import a copy
    </button>
{:else if message}
    <button class="row" onclick={read}><RotateCcw />Check again</button>
{:else}
    <p role="status">Looking for settings…</p>
{/if}

<style>
    p {
        font-size: 0.88em;
        line-height: 1.4;
        opacity: 0.86;
        margin: 0.65em 0.5em;
    }
    div {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 0.55em;
        padding: 0.38em 0.5em;
    }
    .copy strong {
        flex: 1;
        overflow-wrap: anywhere;
    }
    .copy small {
        font-size: 0.9em;
        opacity: 0.84;
    }
    .copy :global(svg) {
        flex: none;
    }
    .primary {
        color: var(--accent);
        background: #ffffff0e;
    }
</style>
