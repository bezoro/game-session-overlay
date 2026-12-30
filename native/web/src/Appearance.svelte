<script lang="ts">
    import { onDestroy, tick, untrack } from "svelte";
    import { invoke } from "@tauri-apps/api/core";
    import {
        Check,
        ChevronUp,
        ChevronDown,
        RotateCcw,
        Star,
        Plus,
        Trash2,
        Copy,
        Sun,
        Moon,
    } from "@lucide/svelte";
    import KeyboardPanel from "./KeyboardPanel.svelte";
    import {
        channels,
        accents,
        colorPreset,
        lightSurfaces,
        contrast,
        copy,
        defaults,
        hex,
        hsv,
        rgb,
        valid,
        type Color,
        type Theme,
    } from "./themes";
    import { focusFirst, move } from "./navigation";
    let {
        original,
        pad,
        swapXY,
        bank,
        preview,
        apply,
        remove,
        cancel,
        ask,
        notify,
        demo,
        token,
    }: {
        original: Theme;
        pad: boolean;
        swapXY: boolean;
        bank: Theme[];
        preview: (value: Theme | undefined) => void;
        apply: (value: Theme, replacing?: string) => void;
        remove: (name: string) => void;
        cancel: () => void;
        ask: (text: string, action: () => void) => void;
        notify: (s: unknown) => void;
        demo: boolean;
        token: number;
    } = $props();
    let editing = $state(untrack(() => bank.find(t => t === original)?.name));
    let draft = $state(untrack(() => {
        const value = copy(original);
        if (!editing && bank.some(t => t.name === value.name)) value.name = unique(value.name);
        return value;
    }));
    const light = $derived(lightSurfaces(draft.colors));
    let alternate: Theme["colors"] | undefined;
    function setScheme(toLight: boolean) {
        if (light === toLight) return;
        const colors = alternate && lightSurfaces(alternate) === toLight
            ? alternate
            : colorPreset(toLight, draft.colors.accent);
        alternate = { ...draft.colors };
        draft.colors = colors;
    }
    function resetColor(name: Color) {
        const preset = !light && !lightSurfaces(original.colors)
            ? defaults(original.colors.accent).colors
            : colorPreset(light, original.colors.accent);
        paint(name, preset[name], draft);
    }
    const tabs = ["Basic", "Palette", "Layout", "Library"] as const;
    let tab = $state<(typeof tabs)[number]>("Basic");
    let key = $state<Color>(),
        typing = $state<"Name" | "Hex">();
    let tone = $state(hsv("#ffc038"));
    let picked = $state("#ffc038");
    let field = $state<HTMLButtonElement>();
    type ThemeFile = { filename: string; theme?: Theme };
    type FileView = { files?: ThemeFile[]; failed?: boolean };
    let fileView = $state.raw<FileView>();
    let importButton = $state<HTMLButtonElement>();
    let exporting = $state(false);
    let pressure: number;
    let saved = $state<HTMLElement>();
    let alive = true;
    function swatches(id: string): string[] {
        try {
            const saved = JSON.parse(localStorage.getItem(id) ?? "[]");
            return Array.isArray(saved)
                ? saved
                      .filter((c) => typeof c === "string" && hex.test(c))
                      .slice(0, 8)
                : [];
        } catch {
            return [];
        }
    }
    let recent = $state(swatches("colors.recent"));
    let favorites = $state(swatches("colors.favorites"));
    function remember(items: string[], value: string) {
        return [value, ...items.filter((x) => x !== value)].slice(0, 8);
    }
    function updateFavorite() {
        favorites = favorites.includes(picked)
            ? favorites.filter((c) => c !== picked)
            : remember(favorites, picked);
        localStorage.setItem("colors.favorites", JSON.stringify(favorites));
    }
    function paint(which: Color, value: string, theme: Theme) {
        if (which === "accent")
            for (const k of ["fill", "focus", "indicator"] as const)
                if (theme.colors[k] === theme.colors.accent)
                    theme.colors[k] = value;
        theme.colors[which] = value;
    }
    const shown = $derived.by(() => {
        const t = copy(draft);
        if (key) paint(key, picked, t);
        return t;
    });
    $effect(() => preview(shown));
    onDestroy(() => {
        alive = false;
        clearInterval(pressure);
        preview(undefined);
    });
    async function first() {
        await tick();
        if (!alive) return;
        document.querySelector("main")?.scrollTo(0, 0);
        if (field) field.focus();
        else void focusFirst();
    }
    function set(value: string) {
        picked = value;
        tone = hsv(value);
    }
    function open(which: Color) {
        key = which;
        set(draft.colors[which]);
        void first();
    }
    function change(channel: keyof typeof tone, amount: number) {
        const n = tone[channel] + amount;
        tone[channel] =
            channel === "h" ? (n + 360) % 360 : Math.max(0, Math.min(100, n));
        picked = rgb(tone);
    }
    async function closePicker(accept: boolean) {
        if (!key) return;
        const old = key;
        if (accept) {
            paint(key, picked, draft);
            recent = remember(recent, picked);
            localStorage.setItem("colors.recent", JSON.stringify(recent));
        }
        key = undefined;
        clearInterval(pressure);
        await tick();
        document
            .querySelector<HTMLElement>('[data-color="' + old + '"]')
            ?.focus();
    }
    export function adjustOpacity(value: number) {
        clearInterval(pressure);
        if (!key || typing || !value || saved?.contains(document.activeElement)) return;
        const step = () => change("a", Math.sign(value));
        step();
        pressure = window.setInterval(step, 135 - 10 * Math.abs(value));
    }
    export function handleKey(input: string) {
        if (key && saved?.contains(document.activeElement)) {
            if (input === "Escape" || input === "y") {
                field?.focus();
                return true;
            }
            if (input.startsWith("Arrow")) {
                move(saved, input);
                return true;
            }
        }
        if (input === "Escape") {
            if (typing) {
                typing = undefined;
                void first();
                return true;
            }
            if (key) {
                void closePicker(false);
                return true;
            }
            if (fileView) {
                void closeFiles();
                return true;
            }
            return false;
        }
        if (typing) return input === "PageUp" || input === "PageDown";
        if (!key) return false;
        if (input === "PageUp" || input === "PageDown") {
            change("h", input === "PageUp" ? -3 : 3);
            return true;
        }
        if (input === "x") {
            typing = "Hex";
            void first();
            return true;
        }
        if (input === "y") {
            saved?.querySelector("button")?.focus();
            return true;
        }
        if (field !== document.activeElement) return false;
        if (input === "Enter") {
            void closePicker(true);
            return true;
        }
        if (input.startsWith("Arrow")) {
            change(
                input === "ArrowLeft" || input === "ArrowRight" ? "s" : "v",
                input === "ArrowLeft" || input === "ArrowDown" ? -1 : 1,
            );
            return true;
        }
        return false;
    }
    function setText(text: string) {
        const value = text.trim();
        if (typing === "Hex") {
            const code = "#" + value.replace(/^#/, "");
            if (!hex.test(code)) {
                notify("Enter 6 or 8 hex digits");
                return;
            }
            set(code);
        } else {
            if (!value || value.length > 40) {
                notify("Use 1 to 40 characters");
                return;
            }
            draft.name = value;
        }
        typing = undefined;
        void first();
    }
    function unique(name: string) {
        let i = 1;
        while (bank.some((t) => t.name === name.slice(0, 32) + " " + i)) i++;
        return name.slice(0, 32) + " " + i;
    }
    function choose(t: Theme, duplicate = false) {
        alternate = undefined;
        draft = copy(t);
        editing = duplicate ? undefined : t.name;
        if (duplicate) draft.name = unique(t.name);
        tab = "Basic";
        fileView = undefined;
        void first();
    }
    async function closeFiles() {
        fileView = undefined;
        await tick();
        if (alive) importButton?.focus();
    }
    function inspectFile([filename, data]: [string, string]): ThemeFile {
        try {
            const theme = JSON.parse(data);
            if (valid(theme)) return { filename, theme };
        } catch {
            // Keep broken files identifiable without offering to apply them.
        }
        return { filename };
    }
    async function files() {
        // Use the view itself to distinguish a new request after Back.
        const pending: FileView = {};
        fileView = pending;
        void first();
        try {
            const results: [string, string][] = demo
                ? [["Demo.json", JSON.stringify(draft)]]
                : await invoke("import_themes");
            if (alive && fileView === pending)
                fileView = { files: results.map(inspectFile) };
        } catch {
            if (alive && fileView === pending) fileView = { failed: true };
        }
    }
    async function write() {
        if (exporting) return;
        if (demo) {
            notify("Export preview");
            return;
        }
        exporting = true;
        try {
            await invoke("export_theme", {
                data: JSON.stringify(draft),
                token,
            });
            if (alive) notify("Saved in Documents / Game Session Overlay Themes");
        } catch {
            if (alive) notify("Theme export failed");
        } finally {
            exporting = false;
        }
    }
    function save() {
        if (
            !valid(draft) ||
            bank.some((t) => t.name === draft.name && t.name !== editing)
        ) {
            notify("Choose a unique theme name");
            return;
        }
        if (
            contrast(draft) < 4.5 ||
            draft.opacity < 60 ||
            draft.colors.text.length === 9
        )
            ask("Text may be hard to read. Apply anyway?", () =>
                apply(copy(draft), editing),
            );
        else apply(copy(draft), editing);
    }
</script>

{#if typing}
    <KeyboardPanel
        local
        destination={typing === "Name" ? "Theme name" : "Hex color"}
        send={setText}
        fallback={() => {
            typing = undefined;
            void first();
        }}
    />
{:else if key}
    <h2 class="label">{key}</h2>
    <div class="pair">
        <button onclick={() => set(draft.colors[key!])}>
            <i style:background={draft.colors[key]}></i>Original
        </button>
        <button
            onclick={() => {
                typing = "Hex";
                void first();
            }}
        >
            <i style:background={picked}></i>{picked}
        </button>
    </div>
    <button
        class="field"
        bind:this={field}
        aria-label="Accept color"
        style:--h={tone.h}
        onpointerdown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onpointermove={(e) => {
            if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
            const r = e.currentTarget.getBoundingClientRect();
            tone.s = Math.round(
                100 * Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)),
            );
            tone.v = Math.round(
                100 *
                    Math.max(
                        0,
                        Math.min(1, 1 - (e.clientY - r.top) / r.height),
                    ),
            );
            picked = rgb(tone);
        }}
        onclick={(e) => {
            if (e.detail === 0) void closePicker(true);
            else {
                const r = e.currentTarget.getBoundingClientRect();
                tone.s = Math.round(
                    100 *
                        Math.max(
                            0,
                            Math.min(1, (e.clientX - r.left) / r.width),
                        ),
                );
                tone.v = Math.round(
                    100 *
                        Math.max(
                            0,
                            Math.min(1, 1 - (e.clientY - r.top) / r.height),
                        ),
                );
                picked = rgb(tone);
            }
        }}
    >
        <span style:left={tone.s + "%"} style:top={100 - tone.v + "%"}></span>
    </button>
    <div class="pair channel">
        <button onclick={() => change("h", -3)}>Hue -</button><b>
            {tone.h}&deg;
        </b><button onclick={() => change("h", 3)}>Hue +</button>
    </div>
    <div class="pair channel">
        <button onclick={() => change("a", -1)}>Opacity -</button><b>
            {tone.a}%
        </b><button onclick={() => change("a", 1)}>Opacity +</button>
    </div>
    <p class="keys">
        <span>{pad ? "LB / RB" : "PgUp / PgDn"} · Hue</span>
        {#if pad}<span>LT / RT · Opacity</span>{/if}
        <span>{pad && swapXY ? "Y" : "X"} · Hex</span>
        <span>{pad && swapXY ? "X" : "Y"} · Saved colors</span>
    </p>
    <div class="pair">
        <button onclick={() => closePicker(false)}>Cancel</button><button
            onclick={() => closePicker(true)}
        >
            <Check />Accept
        </button>
    </div>
    <div bind:this={saved} class="saved">
        <button class="row" onclick={updateFavorite}>
            <Star />{favorites.includes(picked)
                ? "Remove favorite"
                : "Add favorite"}
        </button>
        {#each [favorites, recent] as list, j}
            {#if list.length}<h3>{j ? "Recent" : "Favorites"}</h3>
                <div class="swatches">
                    {#each list as color}<button
                            aria-label={color}
                            onclick={() => {
                                set(color);
                                field?.focus();
                            }}
                        >
                            <i style:background={color}></i>
                        </button>{/each}
                </div>{/if}
        {/each}
    </div>
{:else if fileView}
    <h2>Import theme</h2>
    <p>Documents / Game Session Overlay Themes</p>
    <button class="row" onclick={closeFiles}>Back</button>
    {#if fileView.failed}
        <p role="status">Theme folder unavailable</p>
        <button class="row" onclick={files}><RotateCcw />Try again</button>
    {:else if fileView.files}
        {#each fileView.files as { filename, theme }}
            <button
                class="row"
                disabled={!theme}
                onclick={() => {
                    if (theme) choose(theme, bank.some(t => t.name === theme.name));
                }}
            >
                {#if theme}
                    <span class="samples" aria-hidden="true">
                        {#each [theme.colors.panel, theme.colors.text, theme.colors.accent] as color}
                            <i style:background={color}></i>
                        {/each}
                    </span>
                {/if}
                <span class="fileInfo">{theme?.name ?? "Invalid theme"}<small>{filename}</small></span>
            </button>
        {:else}
            <p role="status">No JSON themes found</p>
        {/each}
        {#if fileView.files.some(item => item.theme)}
            <p>Preview a theme, then choose Apply to save it to this profile.</p>
        {/if}
    {:else}
        <p role="status">Looking for themes…</p>
    {/if}
{:else}
    <h2>Appearance</h2>
    <div class="pair tabs">
        {#each tabs as name}<button
                aria-pressed={tab === name}
                onclick={() => (tab = name)}
            >
                {name}
            </button>{/each}
    </div>
    {#if tab === "Basic"}
        <button
            class="row"
            onclick={() => {
                typing = "Name";
                void first();
            }}
        >
            Name<small>{draft.name}</small>
        </button>
        <div class="pair schemes" role="group" aria-label="Color scheme">
            <button aria-pressed={!light} onclick={() => setScheme(false)}>
                <Moon />Dark
            </button>
            <button aria-pressed={light} onclick={() => setScheme(true)}>
                <Sun />Light
            </button>
        </div>
        <div class="pair accents">
            {#each accents(light) as color, i}
                <button onclick={() => paint("accent", color, draft)}>
                    <i style:background={color}></i>{["Amber", "Ice", "Mint"][i]}
                </button>
            {/each}
        </div>
        <button class="row" data-color="accent" onclick={() => open("accent")}>
            Accent<small>{draft.colors.accent}</small><i style:background={draft.colors.accent}></i>
        </button>
        <button
            class="row"
            onclick={() =>
                (draft.density =
                    draft.density === "Standard"
                        ? "Spacious"
                        : draft.density === "Spacious"
                          ? "Compact"
                          : "Standard")}
        >
            Density<small>{draft.density}</small>
        </button>
        {#each ["radius", "opacity", "blur"] as name}
            {@const k = name as "radius" | "opacity" | "blur"}
            <div class="pair measure">
                <button
                    aria-label={"Decrease " + name}
                    onclick={() => (draft[k] = Math.max(0, draft[k] - 5))}
                >
                    -
                </button>
                <span class="label">{k}</span><b>{draft[k]}%</b>
                <button
                    aria-label={"Increase " + name}
                    onclick={() => (draft[k] = Math.min(100, draft[k] + 5))}
                >
                    +
                </button>
            </div>
        {/each}
    {:else if tab === "Palette"}
        {#each channels as name}
            <div class="pair">
                <button
                    class="row label"
                    data-color={name}
                    onclick={() => open(name)}
                >
                    <i style:background={draft.colors[name]}></i>{name}<small>
                        {draft.colors[name]}
                    </small>
                </button>
                <button
                    class="reset"
                    aria-label={"Reset " + name}
                    onclick={() => resetColor(name)}
                >
                    <RotateCcw />
                </button>
            </div>
        {/each}
    {:else if tab === "Layout"}
        <h3>Session order</h3>
        {#each draft.layout as name, i (name)}
            <div class="pair order">
                <span>{name}</span>
                {#each [-1, 1] as direction}
                    <button
                        disabled={!draft.layout[i + direction]}
                        aria-label={"Move " +
                            name +
                            (direction < 0 ? " up" : " down")}
                        onclick={() => {
                            draft.layout.splice(i, 1);
                            draft.layout.splice(i + direction, 0, name);
                        }}
                    >
                        {#if direction < 0}<ChevronUp />{:else}<ChevronDown
                            />{/if}
                    </button>
                {/each}
            </div>
        {/each}
    {:else}
        <button
            class="row"
            onclick={() => choose(defaults(lightSurfaces(original.colors) ? colorPreset(false, original.colors.accent).accent : original.colors.accent), true)}
        >
            <Plus />New theme
        </button>
        {#each bank as theme}
            <div class="pair">
                <button class="row file" onclick={() => choose(theme)}>
                    <i style:background={theme.colors.accent}></i>{theme.name}
                </button>
                <button
                    class="reset"
                    aria-label={"Duplicate " + theme.name}
                    onclick={() => choose(theme, true)}
                >
                    <Copy />
                </button>
                <button
                    class="reset"
                    aria-label={"Delete " + theme.name}
                    onclick={() =>
                        ask(
                            "Delete " +
                                theme.name +
                                " and reset affected profiles?",
                            () => remove(theme.name),
                        )}
                >
                    <Trash2 />
                </button>
            </div>
        {/each}
        <button class="row" bind:this={importButton} onclick={files}>
            Import theme
        </button>
        <button class="row" aria-disabled={exporting} onclick={write}>
            {exporting ? "Exporting…" : "Export theme"}
        </button>
    {/if}
    {#if contrast(shown) < 4.5 || shown.opacity < 60}<p class="alert">
            Low contrast · X + Y or F9 restores readability
        </p>{/if}
    <div class="pair actions">
        <button onclick={cancel}>Cancel</button><button onclick={save}>
            <Check />Apply
        </button>
    </div>
    <button
        class="row"
        onclick={() => {
            alternate = undefined;
            draft = { ...defaults("#ffc038"), name: draft.name };
        }}
    >
        <RotateCcw />Restore defaults
    </button>
    <p>Hold X + Y or press F9 to recover the default appearance.</p>
{/if}

<style>
    .label {
        text-transform: capitalize;
    }
    .tabs {
        font-size: 0.87em;
        margin: 0.35em 0;
    }
    .tabs button {
        padding: 0.65em 0.15em;
    }
    .schemes {
        min-height: 2.55em;
        padding: 0.15em;
        background: color-mix(in srgb, var(--text) 6%, transparent);
        border-radius: calc(var(--round) + 0.15em);
    }
    .schemes button {
        padding: 0.3em;
    }
    .pair.accents,
    .pair.measure {
        min-height: 2.65em;
    }
    .accents button {
        padding-inline: 0;
        gap: 0.42em;
    }
    .schemes button[aria-pressed="true"] {
        background: var(--panel);
        color: var(--accent);
        box-shadow: 0 0.1em 0.35em #0002;
    }
    .tabs button[aria-pressed="true"],
    .actions button:last-child {
        color: var(--accent);
        background: color-mix(in srgb, var(--accent) 10%, transparent);
    }
    i {
        width: 1.2em;
        height: 1.2em;
        border: 1px solid var(--border);
        border-radius: 50%;
        flex: none;
    }
    .field {
        width: 94%;
        height: 8em;
        position: relative;
        margin: 1em auto;
        touch-action: none;
        background:
            linear-gradient(transparent, black),
            linear-gradient(90deg, white, hsl(var(--h) 100% 50%));
    }
    .field span {
        position: absolute;
        width: 1em;
        height: 1em;
        transform: translate(-50%, -50%);
        border: 2px solid white;
        box-shadow: 0 0 0 0.12em black;
        border-radius: 50%;
    }
    .channel {
        align-items: center;
    }
    .channel b {
        text-align: center;
        min-width: 3.3em;
        font-variant-numeric: tabular-nums;
    }
    .keys {
        display: flex;
        justify-content: space-evenly;
        flex-wrap: wrap;
        gap: .4em .8em;
    }
    .swatches {
        display: grid;
        grid-template-columns: repeat(4, 1fr);
    }
    .pair.measure, .pair.order { align-items: center; }
    .measure span,
    .order span {
        flex: 1;
    }
    .measure button,
    .order button,
    .reset {
        flex: 0 0 3em;
        font-size: 1.08em;
    }
    .actions {
        margin: 0.45em 0;
    }
    .file, .fileInfo {
        min-width: 0;
        overflow-wrap: anywhere;
    }
    .fileInfo small {
        display: block;
        font-size: 0.81em;
        font-weight: 400;
        opacity: 0.8;
        margin-top: 0.22em;
    }
    .samples {
        display: flex;
    }
    .samples i + i {
        margin-left: -0.3em;
    }
    p {
        font-size: 0.84em;
        opacity: 0.8;
    }
    .alert {
        color: var(--warning);
    }
</style>
