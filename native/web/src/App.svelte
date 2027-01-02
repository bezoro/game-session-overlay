<script lang="ts">
    import type { AudioUndo, Playback, RestoredAudio } from "./desktop";
    import { describeUndo, demoAudio } from "./profileAudio";
    import { onMount, tick } from "svelte";
    import KeyboardPanel from "./KeyboardPanel.svelte";
    import { MousePointer2 } from "@lucide/svelte";
    import AppIcon from "./AppIcon.svelte";
    import MouseMode from "./MouseMode.svelte";
    import DisplayDetails from "./DisplayDetails.svelte";
    import Appearance from "./Appearance.svelte";
    import Updates from "./Updates.svelte";
    import { library, defaults as themeDefaults, css as themeCss, lightSurfaces, type Theme } from "./themes";
    import Gallery from "./Gallery.svelte";
    import PlayniteLocation, { readLocation, type Installation } from "./PlayniteLocation.svelte";
    import { invoke } from "@tauri-apps/api/core";
    import {
        ArrowLeft,
        ArrowUp,
        ArrowDown,
        ChevronDown,
        ChevronRight,
        Gamepad2,
        MicOff,
        Mic,
        Headphones,
        Camera,
        Keyboard,
        Play,
        Pause,
        SkipForward,
        SkipBack,
        SlidersHorizontal,
        Ellipsis,
        Monitor,
        Scaling,
        Plus,
        Trash2,
        ShieldCheck,
        ShieldQuestion,
        Pin,
        Minus,
        Maximize,
        Info,
        X,
        Music,
        Power,
        Settings,
        Palette,
        Check,
        RefreshCw,
        Undo2,
    } from "@lucide/svelte";
    import Brand from "./Brand.svelte";
    import Volume from "./Volume.svelte";
    import {
        desktop,
        native,
        fixture,
        type Channel,
        type Target,
        type Media,
        type Mixer,
        type Session,
        type Operation,
        type HideInput,
        type Transport,
    } from "./desktop";
    import { load, shortcuts, type Shortcut } from "./profiles";
    import { move, focusFirst, items } from "./navigation";
    const tabs = ["Session", "Apps", "System"];
    const names: Record<string, string> = {
        A: "Enter",
        B: "Esc",
        LB: "PgUp",
        RB: "PgDn",
    };
    let slideTab = $state(false);
    let tab = $state(0),
        page = $state(""),
        pad = $state(false),
        pointer = $state(false),
        picker = $state(false),
        message = $state(""),
        clock = $state(""),
        hidden = $state(native);
    let session = $state<Session>({
        generation: 0,
        demo: false,
        controller: null,
        elevated: null,
        windows: [],
        foreground: null,
    });
    let mixer = $state<Mixer>({ channels: [], microphone: null }),
        media = $state<Media | null>(null);
    let profiles = $state(load()),
        profile = $derived(
            profiles.profiles.find((x) => x.name === profiles.active)!,
        );
    let themes = $state(library());
    let editor = $state<ReturnType<typeof Appearance>>();
    let updates = $state<ReturnType<typeof Updates>>();
    let draft = $state<Theme>();
    let recovery = $state(false);
    const assigned = $derived(themes.find(t=>t.name===profile.theme));
    const appearance = $derived(recovery ? themeDefaults("#ffc038") : draft ?? assigned ?? themeDefaults(profile.accent));
    function saveThemes(next: Theme[], bindings: typeof profiles.profiles) {
        // The library and its profile references live in separate v1 keys.
        // Restore the exact previous library if updating those references fails.
        try {
            const before = localStorage.getItem("themes.v1");
            localStorage.setItem("themes.v1", JSON.stringify(next));
            try {
                persistProfiles(profiles.active, bindings);
            } catch (error) {
                if (before === null) localStorage.removeItem("themes.v1");
                else localStorage.setItem("themes.v1", before);
                throw error;
            }
        } catch {
            notify("Could not save theme changes");
            return false;
        }
        themes = next;
        void back();
        return true;
    }
    function applyTheme(theme: Theme, replacing?: string) {
        const next = themes.filter(t => t.name !== replacing);
        next.push(theme);
        const bindings = profiles.profiles.map(p =>
            p === profile || (replacing && p.theme === replacing)
                ? { ...p, theme: theme.name }
                : p,
        );
        saveThemes(next, bindings);
    }
    function removeTheme(name: string) {
        const next = themes.filter(t => t.name !== name);
        const bindings = profiles.profiles.map(p =>
            p.theme === name ? { ...p, theme: undefined } : p,
        );
        if (saveThemes(next, bindings))
            notify("Theme deleted. Affected profiles use their original colors.");
    }
    function recover(){
        if(recovery)return;
        cancelPad();
        picker=false;
        popup.close();
        changeTab(0);
        recovery=true;
        ask("Restore this profile's default appearance?",()=>{
            delete profile.theme;
            profile.scale=100;
            profile.accent="#ffc038";
            try {
                save();
            } catch {
                notify("Defaults restored for this session only");
            }
        });
    }
    let selected = $state(""),
        game = $derived(
            session.windows.find((x) => x.id === session.foreground),
        ),
        target = $derived(session.windows.find((x) => x.id === selected));
    // Keep only the current game's artwork through B, Escape and Guide hides.
    const launcher = $derived(game && launcherFor(game));
    const bannerId = $derived(session.demo || launcher ? undefined : game?.id);
    let gameArt = $state<string>();
    const banner = $derived(launcher ? `url(/${launcher}.webp)` : gameArt);
    $effect(() => {
        const id = bannerId;
        let active = true;
        gameArt = undefined;
        if (id) invoke<string | null>("artwork", {id, banner:true}).then(src => {
            if (active && src) gameArt = "url(" + src + ")";
        }).catch(() => {});
        return () => { active = false; };
    });
    let list = $derived(
        [...session.windows].sort(
            (a, b) => Number(b.id === game?.id) - Number(a.id === game?.id),
        ),
    );
    const recent = $derived(
        (session.recent ?? []).flatMap((id) =>
            list.filter((t) => t.id === id && id !== session.opening),
        ),
    );
    let modal = $state(""),
        confirm = () => {},
        popup: HTMLDialogElement,
        main: HTMLElement;
    let timer: number,
        epoch = 0,
        repeat: number,
        loading = false;
    let trail = $state<{ page: string; index: number; scroll: number }[]>([]);
    let batteryHint = $derived(
        session.controller?.Level ??
            (session.controller?.Source === "WiredOrVirtual"
                ? "Battery unavailable. No reliable charge level from Windows."
                : "Battery unavailable"),
    );
    let warned: Session["controller"] = null;
    function checkBattery(reading: Session["controller"]) {
        const level = reading?.Level;
        if (warned?.Slot !== reading?.Slot || level === "Medium" || level === "Full")
            warned = null;
        // A failed read is not evidence of recovery. Warn only once at each
        // severity for the active pad, even if the provider briefly fails.
        const moreUrgent = level === "Empty" && warned?.Level !== "Empty";
        if ((moreUrgent || (level === "Low" && !warned)) && !message) {
            notify(level === "Low" ? "Controller battery low" : "Controller battery critical");
            warned = reading;
        }
    }
    function notify(s: unknown) {
        message = String(s);
        clearTimeout(timer);
        timer = window.setTimeout(() => (message = ""), 3200);
    }
    const displays = {
        primary: "Primary display",
        game: "Follow game",
        active: "Active window",
        priority: "Priority list",
    } as const;
    let placement = $derived(profile.placement ?? "primary");
    type Rule = { id: string; name: string };
    const candidates: Rule[] = [
        { id: "playnite", name: "Playnite" },
        { id: "steam", name: "Steam" },
        { id: "epic", name: "Epic Games Launcher" },
        { id: "gog", name: "GOG Galaxy" },
        { id: "game", name: "Game" },
        { id: "active", name: "Active window" },
    ];
    type ConnectedDisplay = Rule & { resolution: string | null };
    let monitors = $state<Rule[] | null>();
    const demoMonitors = $derived(session.demo);
    let priorities = $derived(
        profile.priority ??
            candidates.filter((c) =>
                ["playnite", "steam", "epic", "game", "active"].includes(c.id),
            ),
    );
    function placementValue() {
        return profile.placement === "priority"
            ? { priority: priorities.map((r) => r.id) }
            : (profile.placement ?? "primary");
    }
    $effect(() => {
        if (hidden || page !== "Priority list") return;
        if (demoMonitors) {
            monitors = [
                { id: "tv", name: "Living room TV · 3840×2160" },
                { id: "desk", name: "Desktop · 2560×1440" },
            ];
            return;
        }
        // A stream can reconnect at another resolution while this list is open.
        // Never allow a late reply from a previous visit to replace this one.
        monitors = undefined;
        let active = true;
        let timer: number;
        async function read() {
            const list = await invoke<ConnectedDisplay[]>("displays").catch(() => null);
            if (!active) return;
            // An empty snapshot can also mean Windows is changing the display topology.
            monitors = list?.length
                ? list.map(({ id, name, resolution }) => ({
                      id,
                      name: resolution ? name + " · " + resolution : name,
                  }))
                : null;
            timer = window.setTimeout(read, 3000);
        }
        void read();
        return () => {
            active = false;
            clearTimeout(timer);
        };
    });
    function currentDisplay(rule: Rule) {
        return monitors?.find(display => display.id === rule.id);
    }
    function changeOrder(order: Rule[]) {
        profile.priority = order.map(rule => currentDisplay(rule) ?? rule);
        profile.placement = "priority";
        save();
    }
    async function shiftRule(index: number, delta: number) {
        const next = [...priorities];
        const [rule] = next.splice(index, 1);
        const dest = index + delta;
        next.splice(dest, 0, rule);
        changeOrder(next);
        await tick();
        const row = main.querySelectorAll<HTMLElement>(".priorityRow")[dest];
        (
            row?.querySelectorAll("button")[
                delta > 0 ? 1 : 0
            ] as HTMLButtonElement
        )?.focus();
        if (!row?.contains(document.activeElement))
            row?.querySelector<HTMLButtonElement>(
                "button:not(:disabled)",
            )?.focus();
    }
    function save() {
        localStorage.setItem("profiles.v1", JSON.stringify(profiles));
        updatePlacement();
    }
    function updatePlacement() {
        if (native)
            invoke("guide_display", {
                placement: placementValue(),
            }).catch(notify);
        if (native && !hidden) void applyPanelSide(openingToken).catch(notify);
    }
    function applyPanelSide(token: number) {
        return invoke("set_side", { token, right: profile.side === "Right" });
    }
    let profileName = $state("");
    let quick = $derived(profile.quick ?? shortcuts.slice(0, 2));
    function renameProfile() {
        const name = profileName.trim();
        if (
            !name ||
            profiles.profiles.some(
                (p) =>
                    p !== profile &&
                    p.name.toLowerCase() === name.toLowerCase(),
            )
        ) {
            notify("Choose a unique profile name");
            return;
        }
        try {
            const renamed = profiles.profiles.map(p => p === profile ? {...p, name} : p);
            persistProfiles(name, renamed);
            profileName = name;
            notify("Profile renamed");
        } catch {
            notify("Could not save the profile name");
        }
    }
    async function useProfileName(text: string) {
        profileName = text.trim();
        await back();
        main.querySelector<HTMLButtonElement>("[data-rename]")?.focus();
    }
    async function editQuick(next: Shortcut[], focusIndex: number) {
        profile.quick = next;
        save();
        await tick();
        const rows = main.querySelectorAll(".priorityRow");
        if (!rows.length) await focusFirst();
        else
            rows[Math.min(focusIndex, rows.length - 1)]
                ?.querySelector<HTMLButtonElement>("button:not(:disabled)")
                ?.focus();
    }
    function moveQuick(index: number, delta: number) {
        const items = [...quick];
        const [item] = items.splice(index, 1);
        items.splice(index + delta, 0, item);
        editQuick(items, index + delta);
    }
    function rememberAudio() {
        const device = playbackDevices?.devices.find(
            (d) => d.id === playbackDevices?.master?.id,
        );
        if (
            !device ||
            !playbackDevices?.master ||
            changingOutput ||
            writing.size
        )
            return;
        profile.output = { ...device, volume: playbackDevices.master.percent };
        save();
        notify("Playback settings saved");
    }
    // Store just the previous selection. Never overwrite either profile with
    // an earlier snapshot of its settings. Undo lasts until the next switch.
    let previousProfile = $state<string>();
    function persistProfiles(name: string, list: typeof profiles.profiles) {
        if (!list.some(p => p.name === name)) throw Error("Profile unavailable");
        const json = JSON.stringify({ active: name, profiles: list });
        localStorage.setItem("profiles.v1", json);
        if (localStorage.getItem("profiles.v1") !== json) throw Error("Profile was not saved");
        profiles.profiles = list;
        profiles.active = name;
    }
    function storeSelection(name: string, list = profiles.profiles, undo = false) {
        const previous = profiles.active;
        persistProfiles(name, list);
        if (previous !== name) previousProfile = undo ? undefined : previous;
        if (!list.some(p => p.name === previousProfile)) previousProfile = undefined;
        profileName = name;
    }
    async function choose(name: string, list = profiles.profiles, undo = false) {
        try {
            storeSelection(name, list, undo);
        } catch {
            notify("Could not save the profile selection");
            return;
        }
        picker = false;
        updatePlacement();
        if (page === "Profile name") changeTab(2);
        if (!page && tab === 2) {
            await tick();
            main.querySelectorAll<HTMLButtonElement>(".tile")[
                profiles.profiles.indexOf(profile)
            ]?.focus();
        } else void focusFirst();
    }
    function addProfile() {
        let i = 1;
        while (profiles.profiles.some(x => x.name.toLowerCase() === "profile " + i)) i++;
        const name = "Profile " + i;
        void choose(name, [...profiles.profiles, { ...profile, name }]);
    }
    const offered = new Set<string>();
    let detail = $state("");
    let acceptLabel = $state("Confirm");
    let declineLabel = $state("Cancel");
    let restarting = $state(false);
    async function restartAccess(id: string | null) {
        if (restarting || hidden || !native || session.demo) return;
        const started = epoch;
        restarting = true;
        try {
            await invoke("change_access", { token: openingToken, id });
        } catch (error) {
            if (started === epoch) notify(error);
        } finally {
            restarting = false;
        }
    }
    let pendingFocus = false;
    function nativeFocusConfirmed(token: number) {
        if (hidden || token !== openingToken || (!pendingFocus && !guidePrompt)) return;
        pendingFocus = false;
        if (guidePrompt) {
            guidePrompt = null;
            popup.close();
        }
        offerAccess();
    }
    let guidePrompt = $state<{id: string; name: string} | null>(null);
    type AccessPhase = "offer" | "holding" | "starting" | "cancelled" | "clear";
    let holdBanner: HTMLDivElement;
    let accessHold = $state<{press: number; elevated: boolean; phase: AccessPhase} | null>(null);
    let holdFallback = $state<boolean | null>(null);
    function resetHold() {
        accessHold = null;
        holdFallback = null;
        if (holdBanner?.matches(":popover-open")) holdBanner.hidePopover();
    }
    // Acknowledge a painted banner only. The host owns timing, identity and UAC.
    async function nativeAccessHold(token: number, press: number, elevated: boolean, phase: AccessPhase) {
        if (!native || hidden || token !== openingToken) return;
        if (phase === "offer") holdFallback = elevated;
        if (phase === "clear" && !press) holdFallback = null;
        if (phase !== "holding" && phase !== "offer" && accessHold?.press !== press) return;
        if (phase === "clear") {
            if (holdFallback === null) { resetHold(); return; }
            accessHold = {press: 0, elevated: holdFallback, phase: "offer"};
        } else {
            cancelPad();
            accessHold = {press, elevated, phase};
        }
        await tick();
        if (hidden || token !== openingToken || !accessHold) return;
        if (!holdBanner.matches(":popover-open")) holdBanner.showPopover();
        if (phase === "holding") {
            requestAnimationFrame(() => requestAnimationFrame(() => {
                if (!hidden && token === openingToken && accessHold?.press === press &&
                    accessHold.phase === "holding" && holdBanner.matches(":popover-open"))
                    void invoke("guide_hold_visible", {token, press}).catch(notify);
            }));
        } else if (phase === "cancelled") {
            setTimeout(() => nativeAccessHold(token, press, elevated, "clear"), 1800);
        }
    }
    async function nativeGuidePrompt(token: number, id: string, phase: string) {
        if (!native || hidden || token !== openingToken || phase !== "offer") return;
        const target = session.windows.find(t => t.id === id);
        if (guidePrompt || session.generation !== token || session.opening !== id ||
            !target?.elevated || session.elevated !== false || session.demo || restarting) return;
        cancelPad();
        const offer = session.access;
        if (offer?.kind === "elevate" && offer.window === id)
            offered.delete(offer.kind + offer.instance);
        const title = Array.from(appName(target));
        const name = title.length > 48 ? title.slice(0, 47).join("") + "…" : title.join("");
        guidePrompt = {id, name};
        await tick();
        if (hidden || token !== openingToken || guidePrompt?.id !== id) return;
        if (!popup.open) popup.showModal();
        dialogOpen = true;
        requestAnimationFrame(() => requestAnimationFrame(() => {
            if (!hidden && token === openingToken && guidePrompt?.id === id && popup.open)
                void invoke("guide_prompt_visible", {token, id}).catch(notify);
        }));
    }
    function offerAccess() {
        const offer = session.access;
        if (!offer || pendingFocus || guidePrompt || hidden || popup.open || picker || tab || page || restarting ||
            !native || session.demo || session.generation !== openingToken) return;
        const key = offer.kind + offer.instance;
        if (offered.has(key)) return;
        if (offer.kind === "elevate") {
            if (session.elevated !== false || game?.id !== offer.window || game.elevated !== true) return;
            ask(appName(game) + " is running as administrator",
                () => restartAccess(offer.window), "Restart as administrator", "Not now",
                session.steam ? "Closing this game or opening Steam Overlay may require the same access." : "Closing this application may require the same access.");
        } else {
            if (session.elevated !== true) return;
            ask("Return to standard mode?",
                () => restartAccess(null), "Return to standard mode", "Stay elevated",
                "The last game that needed administrator access has closed.");
        }
        offered.add(key);
    }
    function ask(text: string, action: () => void, accept = "Confirm", decline = "Cancel", description = "") {
        detail = description;
        acceptLabel = accept;
        declineLabel = decline;
        modal = text;
        confirm = action;
        popup.showModal();
        dialogOpen = true;
        focusFirst("dialog");
    }
    function removeProfile(name: string) {
        if (profiles.profiles.length <= 1) return;
        ask("Delete " + name + "?", () => {
            const remaining = profiles.profiles.filter(p => p.name !== name);
            if (remaining.length)
                void choose(name === profiles.active ? remaining[0].name : profiles.active, remaining);
        });
    }
    // Keep separate sessions in the mixer. The game and app shortcuts address
    // only the exact set of instances in the displayed snapshot.
    const groups = $derived.by(() => {
        const byPid = new Map<number, Channel[]>();
        for (const c of mixer.channels) {
            if (!c.pid) continue;
            const channels = byPid.get(c.pid) ?? [];
            channels.push(c);
            byPid.set(c.pid, channels);
        }
        const result = new Map<number, Channel>();
        for (const [pid, channels] of byPid) {
            const members = channels.map((c) => c.id).sort();
            result.set(
                pid,
                channels.length === 1
                    ? channels[0]
                    : {
                          id: JSON.stringify(members),
                          pid,
                          members,
                          muted: channels.every((c) => c.muted),
                          active: channels.some((c) => c.active),
                          percent: Math.max(...channels.map((c) => c.percent)),
                      },
            );
        }
        return result;
    });
    function channel(t: Target) {
        return (
            groups.get(t.pid) ??
            (session.demo
                ? mixer.channels.find((c) => c.pid === t.pid)
                : undefined)
        );
    }
    function launcherFor(t: Target) {
        if (/^playnite\.(?:fullscreen|desktop)app\.exe$/i.test(t.process)) return "playnite";
        if (/^steam(?:webhelper)?\.exe$/i.test(t.process)) return "steam";
    }
    function appName(t: Target) {
        const base = t.process.replace(/\.exe$/i, "");
        const client = launcherFor(t);
        if (client === "playnite")
            return /fullscreen/i.test(base) ? "Playnite Fullscreen" : "Playnite";
        if (client === "steam")
            return /^(?:steam\s+)?big picture(?: mode)?$/i.test(t.title.trim())
                ? "Steam Big Picture"
                : "Steam";
        if (!t.gameLibrary && !(t.id === session.foreground && session.steam)) return base;
        const title = t.title.trim().replace(/(?:\.steam| - steam)\s*$/i, "");
        if (title && title.toLowerCase() !== base.toLowerCase()) return title;
        return base.replace(/\.steam$/i, "").replace(/([a-z])([A-Z])/g, "$1 $2");
    }
    function fitTitle(node: HTMLElement) {
        const card = node.parentElement!;
        function fit() {
            if (!card.clientWidth) return;
            node.style.fontSize = "";
            node.style.whiteSpace = "nowrap";
            if (node.scrollWidth > node.clientWidth) {
                const factor = 2 * node.clientWidth / node.scrollWidth;
                node.style.fontSize = Math.max(1.35, factor - 0.02) + "em";
                if (node.scrollWidth > node.clientWidth) node.style.whiteSpace = "normal";
            }
        }
        const resize = new ResizeObserver(fit);
        resize.observe(card);
        const text = new MutationObserver(fit);
        text.observe(node, {subtree:true, characterData:true, childList:true});
        fit();
        return {destroy(){resize.disconnect(); text.disconnect();}};
    }
    let playbackDevices = $state<Playback | null>(null);
    let changingOutput = $state(false);
    const outputName = $derived(
        playbackDevices?.devices.find(
            (d) => d.id === playbackDevices?.defaults.game,
        )?.name,
    );
    function demoOutputs(): Playback {
        return {
            devices: [
                { id: "tv", name: "Living room TV" },
                { id: "headset", name: "Headset" },
            ],
            defaults: { game: "tv", media: "tv" },
            master: {
                id: "tv",
                pid: 0,
                muted: false,
                active: false,
                percent: 45,
            },
        };
    }
    let requestIndex = 0;
    async function readDevices() {
        // A snapshot started mid-write can outlive the write and carry its
        // revision. Keep the live slider until Windows confirms the change.
        if (writing.size || changingOutput) return;
        const request = ++requestIndex;
        const started = epoch,
            revision = audioRevision;
        if (session.demo) {
            playbackDevices ??= demoOutputs();
            return;
        }
        const data = await desktop.outputs().catch(() => null);
        if (
            request === requestIndex &&
            started === epoch &&
            revision === audioRevision &&
            !writing.size &&
            !changingOutput
        )
            playbackDevices = data;
    }
    const simulated = demoAudio();
    let lastAudio = $state.raw<{ name: string; undo: AudioUndo }>();
    type OutputAction = { id: string; level?: number } | { undo: AudioUndo };
    async function changeOutput(action: OutputAction) {
        const state = playbackDevices;
        if (!state || changingOutput || writing.size) {
            notify("Wait for Windows audio and try again");
            return;
        }
        const started = epoch;
        const token = session.generation;
        const trigger = page === "Edit profile"
            ? main.querySelector<HTMLButtonElement>("undo" in action ? "[data-undo-audio]" : "[data-apply-audio]")
            : null;
        changingOutput = true;
        audioRevision++;
        try {
            if ("undo" in action) {
                const result: RestoredAudio = session.demo
                    ? simulated.undo(state, action.undo)
                    : await desktop.undoAudio(action.undo, token);
                lastAudio = undefined;
                if (started !== epoch) return;
                notify({
                    complete: "Previous audio settings restored",
                    keptVolume: "Kept your newer volume setting",
                    keptOutputs: "Outputs changed. Kept your current audio.",
                }[result]);
                return;
            }
            const { id, level } = action;
            if (level === undefined) {
                if (session.demo) simulated.select(state, id);
                else await desktop.output(state.defaults, id, token);
            } else {
                const name = profile.name;
                const applied = session.demo
                    ? simulated.apply(state, id, level)
                    : await desktop.applyAudio(state.defaults, id, level, token);
                if (applied.undo) lastAudio = {name, undo: applied.undo};
                if (started !== epoch) return;
                if (!applied.volumeConfirmed) {
                    notify("Output selected. Check the Windows volume.");
                    return;
                }
            }
            if (started === epoch) notify("Game and media output updated");
        } catch (error) {
            if (started === epoch) notify(error);
        } finally {
            changingOutput = false;
            if (started === epoch) void readDevices();
            // A disabled control loses focus during a slow Windows request.
            // Do not steal it back from a different page or a newer selection.
            await tick();
            if (trigger && started === epoch && page === "Edit profile" &&
                document.activeElement === document.body)
                (trigger.isConnected ? trigger : main.querySelector<HTMLButtonElement>("[data-playback]"))?.focus();
        }
    }
    let mixerRead = -1, mediaRead = -1;
    async function refresh(scope: 'all' | 'windows' = 'all') {
        if (loading || hidden || session.demo) return;
        loading = true;
        const e = epoch,
            revision = audioRevision,
            playback = playbackRevision;
        const acceptPlayback = () =>
            e === epoch &&
            playback === playbackRevision &&
            playbackPending !== epoch;
        try {
            const now = await desktop.session();
            if (e !== epoch) return;
            if (now.demo) {
                const data = fixture();
                session = data.session;
                mixer = data.mixer;
                media = data.media;
                return;
            }
            session = now;
            if (windowFocused) offerAccess();
            checkBattery(now.controller);
            if (selected && !target && page === "Window options") {
                page = "";
                trail = [];
                popup.close();
                notify("Window no longer available");
            }
            if (scope === 'windows') return;
            // Only window discovery gates opening. Bound each optional read
            // independently so a stalled provider cannot block navigation.
            if (page === "Audio output" || page === "Advanced mixer" || page === "Edit profile")
                void readDevices();
            if (mixerRead !== e && !writing.size && !changingOutput) {
                mixerRead = e;
                void desktop.mixer().then(data => {
                    if (e === epoch && revision === audioRevision && !writing.size)
                        mixer = data;
                }).catch(() => {}).finally(() => {
                    if (mixerRead === e) mixerRead = -1;
                });
            }
            if (mediaRead !== e) {
                mediaRead = e;
                void desktop.media(now.generation, undefined, selectedSource).then(data => {
                    if (acceptPlayback()) media = data;
                }).catch(() => {
                    if (acceptPlayback()) {
                        media = null;
                        selectedSource = null;
                    }
                }).finally(() => {
                    if (mediaRead === e) mediaRead = -1;
                });
            }
        } catch (error) {
            if (e === epoch) notify(error);
        } finally {
            if (e === epoch) loading = false;
        }
    }
    let windowFocused = $state(document.hasFocus());
    $effect(() => {
        const hide = pad && !hidden && windowFocused;
        document.documentElement.classList.toggle("padCursor", hide);
        if (native) invoke("controller_cursor", { hide }).catch(notify);
    });
    const cueLabels = { open: "Open", close: "Close", selection: "Selection", slider: "Slider" };
    type Cue = keyof typeof cueLabels;
    const cues = Object.keys(cueLabels) as Cue[];
    function loadSounds() {
        const defaults = { enabled: true, open: true, close: true, selection: true, slider: true };
        try {
            const saved = JSON.parse(localStorage.getItem("navigation.sounds") ?? "{}");
            for (const key of ["enabled" as const, ...cues])
                if (typeof saved?.[key] === "boolean") defaults[key] = saved[key];
        } catch { /* Fall back to the built-in choices. */ }
        return defaults;
    }
    let sounds = $state(loadSounds());
    function toggleSound(key: Cue | "enabled") {
        sounds[key] = !sounds[key];
        // Even if storage is full, muting must reach the native audio worker.
        if (native) invoke("configure_sounds", { settings: $state.snapshot(sounds) }).catch(notify);
        try {
            localStorage.setItem("navigation.sounds", JSON.stringify(sounds));
        } catch {
            notify("Could not save sound settings for the next restart");
        }
    }
    function cue(name: Cue, count = 1) {
        if (!native || !count || hidden || !sounds.enabled || !sounds[name]) return;
        invoke("navigation_sound", {token: openingToken, cue: name, count}).catch(()=>{});
    }
    let openingToken = $state(0);
    let mouseMode = $state<ReturnType<typeof MouseMode>>();
    let gallery = $state<ReturnType<typeof Gallery>>();
    let locationPicker = $state<ReturnType<typeof PlayniteLocation>>();
    let playnite = $state<Installation | null>(readLocation());
    let demoPlaynite = $state<Installation | null>(null);
    const chosenPlaynite = $derived(session.demo ? demoPlaynite : playnite);
    function savePlaynite(selected: Installation | null) {
        if (session.demo) demoPlaynite = selected;
        else playnite = selected;
        void back(trail.length - 1, true);
        notify(selected ? "Playnite location saved" : "Automatic detection enabled");
    }
    let reduceMotion = $state(localStorage.getItem("reduceMotion") === "true");
    function toggleMotion() {
        try {
            localStorage.setItem("reduceMotion", String(!reduceMotion));
            reduceMotion = !reduceMotion;
        } catch {
            notify("Could not save motion preference");
        }
    }
    let dismissOutside = $state(localStorage.getItem("dismissOutside") !== "false");
    async function toggleDismiss() {
        const enabled = !dismissOutside;
        try {
            if (native) await invoke("dismiss_on_click", {enabled});
            localStorage.setItem("dismissOutside", String(enabled));
            dismissOutside = enabled;
        } catch (error) { notify(error); }
    }
    function nativeOutside(token: number, escape = false) {
        if (hidden || token !== openingToken || (!escape && !dismissOutside)) return;
        if (guidePrompt) { if (escape) hide("outsideEscape"); return; }
        if (popup.open || (page === "Edit profile" && profileName !== profile.name)
            || page === "Profile name" || (page === "Keyboard" && main.querySelector("output:not(.empty)"))) {
            if (escape) notify("Finish editing or cancel before closing");
            return;
        }
        hide(escape ? "outsideEscape" : "outsideClick");
    }
    let dialogOpen = $state(false);
    let automation = $state(false);
    function panelInfo() {
        return {
            token: openingToken,
            route: hidden ? "Hidden" : page || tabs[tab],
            current: profiles.active,
            profiles: profiles.profiles.map(p => p.name),
            busy: !hidden && (picker || restarting || changingOutput || startupBusy ||
                dialogOpen || !!updates?.busy() || page === "Display details" || page === "Mouse Mode" || page === "Keyboard" || page === "Profile name" || page === "Appearance" ||
                !!draft || (page === "Edit profile" && profileName !== profile.name)),
        };
    }
    $effect(() => {
        if (automation && !hidden) {
            const panel = panelInfo();
            void invoke("automation_panel", { panel }).catch(notify);
        }
    });
    async function nativeAutomation(id: string) {
        const opening = epoch;
        const panel = panelInfo();
        const blocked = () => !hidden && (popup.open || panelInfo().busy || writing.size > 0);
        const request = await invoke<[string, number] | null>("automation_claim", {
            id, busy: blocked(), panel,
        });
        if (!request) return;
        const [name, expires] = request;
        let stored: string | null = null;
        try {
            if (opening !== epoch || panel.route !== panelInfo().route ||
                panel.current !== profiles.active || blocked() || Date.now() >= expires ||
                !profiles.profiles.some(p => p.name === name)) return;
            storeSelection(name);
            stored = name;
            await invoke("guide_display", { placement: placementValue() });
            if (!hidden && opening === epoch) await applyPanelSide(openingToken);
        } catch (error) {
            stored = null;
            if (!hidden) notify(error);
        } finally {
            await invoke("automation_applied", { id, stored });
        }
    }
    async function show(token = 0, fromPad = false, automate = false, waiting = false) {
        pendingFocus = waiting;
        automation = automate;
        resetHold();
        openingToken = token;
        guidePrompt = null;
        pad = fromPad;
        pointer = false;
        windowFocused = document.hasFocus();
        slideTab = false;
        hidden = false;
        const opening = ++epoch;
        // Detached writes must not block this opening's mixer snapshots.
        pending.clear();
        writing.clear();
        if (!session.demo) playbackDevices = null;
        loading = false;
        picker = false;
        popup?.close();
        page = "";
        trail = [];
        tab = 0;
        if (!native) {
            const f = fixture();
            session = f.session;
            media = f.media;
            mixer = f.mixer;
        } else {
            await refresh();
            if (opening !== epoch) return;
            await applyPanelSide(token).catch(notify);
        }
        if (opening !== epoch) return;
        if (!popup.open) await focusFirst();
        if (native) {
            const started = performance.now();
            let requested = false;
            function reportFocus() {
                if (opening !== epoch) return;
                const elapsed = performance.now() - started;
                if (!document.hasFocus() && elapsed < 500) {
                    if (!requested && elapsed >= 75) {
                        requested = true;
                        void invoke("focus_panel_content", { token }).catch(() => {});
                    }
                    setTimeout(reportFocus, 25);
                    return;
                }
                invoke("frame", { token, webFocus: document.hasFocus() }).catch(
                    notify,
                );
            }
            reportFocus();
        }
    }
    function markHidden() {
        resetHold();
        hidden = true;
        if (guidePrompt) { guidePrompt = null; popup.close(); }
        epoch++;
        cancelPad();
    }
    function hide(input: HideInput = pad ? "controllerBack" : pointer ? "footer" : "escape") {
        if (native) desktop.hide(openingToken, input).catch(notify);
        else markHidden();
    }
    type Startup = "On" | "Off" | "Blocked";
    let startWithWindows = $state<Startup | null>(null);
    let startupButton = $state<HTMLButtonElement>();
    let startupBusy = $state(false);
    let startupError = $state("");
    let demoStartup = true;
    async function checkStartup(enabled?: boolean) {
        if (startupBusy) return;
        startupBusy = true;
        startupError = "";
        try {
            if (session.demo) {
                if (enabled !== undefined) demoStartup = enabled;
                startWithWindows = demoStartup ? "On" : "Off";
            } else {
                startWithWindows = await invoke<Startup>("startup", { enabled: enabled ?? null });
            }
        } catch (error) {
            startWithWindows = null;
            startupError = String(error);
        } finally {
            startupBusy = false;
        }
    }
    function changeTab(i: number) {
        document.documentElement.style.setProperty(
            "--dir",
            i > tab ? "15%" : "-15%",
        );
        slideTab = tab !== (i + 3) % 3;
        tab = (i + 3) % 3;
        page = "";
        trail = [];
        picker = false;
        selected = "";
        focusFirst();
        main.scrollTop = 0;
    }
    function go(next: string, t?: Target) {
        slideTab = false;
        trail.push({
            page,
            index: items(main).indexOf(document.activeElement as HTMLElement),
            scroll: main.scrollTop,
        });
        if (t) selected = t.id;
        page = next;
        if (next === "Preferences") void checkStartup();
        if (next === "Edit profile") profileName = profile.name;
        if (
            next === "Edit profile" ||
            next === "Audio output" ||
            next === "Advanced mixer"
        ) {
            if (!session.demo && !writing.size && !changingOutput) playbackDevices = null;
            const started = epoch;
            void readDevices().then(() => {
                if (started === epoch && page === next && !main.contains(document.activeElement))
                    focusFirst();
            });
        }
        main.scrollTop = 0;
        focusFirst();
    }
    async function back(depth = trail.length - 1, ancestor = false) {
        if (!popup.open && !picker && (updates?.back(ancestor) || locationPicker?.back(ancestor) || mouseMode?.handleKey("Escape") || gallery?.handleKey("Escape") || editor?.handleKey("Escape"))) return;
        if (popup.open) {
            popup.close();
            return;
        }
        if (picker) {
            picker = false;
            document.querySelector<HTMLElement>(".profile")?.focus();
            return;
        }
        if (!trail.length) {
            if (tab) changeTab(0);
            else hide();
            return;
        }
        const prev = trail[depth];
        trail = trail.slice(0, depth);
        page = prev.page;
        await tick();
        items(main)[Math.max(0, prev.index)]?.focus({ preventScroll: true });
        main.scrollTop = prev.scroll;
    }
    async function act(t: Target, op: Operation) {
        const started = epoch;
        try {
            if (session.demo) {
                if (op === "bring") notify("Move to this display · Demo");
                if (op === "close")
                    session.windows = session.windows.filter(
                        (x) => x.id !== t.id,
                    );
                if (
                    op === "minimize" ||
                    op === "restore" ||
                    op === "maximize"
                ) {
                    t.minimized = op === "minimize";
                    t.maximized = op === "maximize";
                }
                if (op === "pin" || op === "unpin") t.pinned = op === "pin";
                if (op === "park" || op === "focus" || op === "maximize" || op === "restore") {
                    hide();
                    return;
                }
            } else {
                await desktop.act(t.id, op, session.generation);
                if (started !== epoch) return;
                if (["focus", "park", "steam", "gamebar", "maximize", "restore"].includes(op))
                    return;
                notify(
                    op === "bring"
                        ? "Window is on this display"
                        : "Window request sent",
                );
            }
            if (op === "close" && page === "Window options" && selected === t.id)
                changeTab(tab);
            await refresh();
        } catch (e) {
            if (started === epoch) notify(e);
        }
    }
    let audioRevision = 0;
    let playbackRevision = 0;
    let playbackPending: number | null = null;
    type VolumeChange = { percent: number } | { muted: boolean };
    type VolumeWrite = { channel: Channel; ids: string[]; change: VolumeChange };
    const pending = new Map<string, VolumeWrite[]>();
    const writing = new Set<string>();
    async function adjust(
        c: Channel,
        change: VolumeChange,
    ) {
        const master = c === playbackDevices?.master;
        if (master && changingOutput) return;
        if ("percent" in change) cue("slider", Math.abs(change.percent - c.percent));
        const ids = c.members ?? [c.id];
        if (c.members) {
            for (const member of mixer.channels)
                if (ids.includes(member.id)) Object.assign(member, change);
        } else Object.assign(c, change);
        if (session.demo) return;
        const token = session.generation;
        const started = epoch;
        const current = () => started === epoch && token === session.generation && !hidden;
        audioRevision++;
        // Groups are built from the exact sessions of one process. Serialize
        // that process's writes per property, even across mixer routes. Never
        // derive the native targets again after a request has been queued.
        const owner = master || !c.pid ? c.id : c.pid;
        const key = JSON.stringify([started, token, master, owner, "percent" in change]);
        const write = { channel: c, ids, change };
        const waiting = pending.get(key);
        if (waiting) {
            // A later group can replace a pending member, but a single member
            // cannot cancel a group that still needs to update other sessions.
            for (let i = waiting.length - 1; i >= 0; i--) {
                if (waiting[i].ids.every(id => ids.includes(id))) waiting.splice(i, 1);
            }
            waiting.push(write);
            return;
        }
        const queue = [write];
        pending.set(key, queue);
        writing.add(key);
        try {
            while (queue.length && current()) {
                const next = queue.shift()!;
                try {
                    const result = master
                        ? await desktop.master(next.channel.id, next.change, token)
                        : await desktop.set(next.ids, next.change, token);
                    if (current() && !queue.some(w => w.ids.includes(next.channel.id)))
                        Object.assign(
                            next.channel,
                            "percent" in next.change
                                ? { percent: result.percent }
                                : { muted: result.muted },
                        );
                } catch (e) {
                    if (current() && !queue.some(w => next.ids.every(id => w.ids.includes(id))))
                        notify(e);
                }
            }
        } finally {
            pending.delete(key);
            writing.delete(key);
        }
    }
    async function mic() {
        const m = mixer.microphone;
        const key = "mic:" + epoch;
        if (!m || writing.has(key)) return;
        writing.add(key);
        audioRevision++;
        const started = epoch;
        try {
            if (session.demo) m.muted = !m.muted;
            else {
                const result = await desktop.mic(
                    m.id,
                    !m.muted,
                    session.generation,
                );
                if (started === epoch) mixer.microphone = result;
            }
        } catch (e) {
            if (started === epoch) notify(e);
        } finally {
            writing.delete(key);
        }
    }
    let sourceOptions = $state<Media[]>([]);
    let selectedSource = $state<string | null>(null);
    let sourceRevision = 0;
    async function mediaPicker() {
        if (playbackPending === epoch) return;
        const opened = epoch,
            serial = ++sourceRevision;
        sourceOptions = [];
        go("Media sources");
        const options = session.demo
            ? [
                  fixture().media,
                  {
                      session_id: "second",
                      title: "Field recordings",
                      artist: "Browser",
                      playing: false,
                      can_previous: false,
                      can_next: false,
                  },
              ]
            : await desktop.sources(session.generation).catch(() => []);
        if (
            opened === epoch &&
            page === "Media sources" &&
            serial === sourceRevision
        )
            sourceOptions = options;
    }
    async function chooseSource(id: string | null) {
        if (playbackPending === epoch) return;
        const started = epoch;
        playbackPending = started;
        playbackRevision++;
        try {
            const next = session.demo
                ? (sourceOptions.find((s) => s.session_id === id) ??
                  fixture().media)
                : await desktop.media(session.generation, undefined, id);
            if (started !== epoch || page !== "Media sources") return;
            selectedSource = id;
            media = next;
            await back();
        } catch (error) {
            if (started === epoch) notify(error);
        } finally {
            if (playbackPending === started) {
                playbackPending = null;
                playbackRevision++;
            }
        }
    }
    async function transport(cmd: Transport) {
        if (!media || playbackPending === epoch) return;
        if (session.demo) {
            if (cmd === "next" || cmd === "previous")
                media.title =
                    media.title === "Afterglow" ? "Night Drive" : "Afterglow";
            else media.playing = cmd === "play";
            return;
        }
        const started = epoch;
        playbackPending = started;
        playbackRevision++;
        try {
            const result = await desktop.media(
                session.generation,
                [media.session_id, cmd],
                selectedSource,
            );
            if (started === epoch) media = result;
        } catch (e) {
            if (started === epoch) notify(e);
        } finally {
            if (playbackPending === started) {
                playbackPending = null;
                playbackRevision++;
            }
        }
    }
    async function typeText(text: string) {
        if (session.demo) return notify("Type text · Demo");
        const started = epoch;
        try {
            await invoke("type_text", { text, token: session.generation, id: session.opening });
        } catch (error) {
            if (started === epoch) notify(error);
        }
    }
    function launch(action: string) {
        if (session.demo) {
            notify(action + " · Demo");
            return;
        }
        if (action === "Playnite" && !chosenPlaynite) {
            const open = session.windows.find(t => t.process.toLowerCase() === "playnite.fullscreenapp.exe");
            if (open) {
                void act(open, "focus");
                return;
            }
        }
        if (action === "Game Bar") {
            if (game) void act(game, "gamebar");
            else notify("Choose a window before opening Game Bar");
            return;
        }
        const started = epoch;
        invoke(action === "Screenshot" ? "capture_display" : "launch", {
            action, token: session.generation,
            playnite: action === "Playnite" ? chosenPlaynite : null,
        })
            .catch((e) => {
                if (started === epoch) notify(e);
            });
    }
    let lastMain: HTMLElement | undefined;
    let activeId = $state("");
    let current = $derived(
        tab === 1 && !page ? list.find((t) => t.id === activeId) : undefined,
    );
    let volumeId = $state<string | undefined>();
    const volumeChannel = $derived(
        playbackDevices?.master?.id === volumeId && volumeId
            ? playbackDevices?.master
            : (mixer.channels.find((c) => c.id === volumeId) ??
                  [...groups.values()].find((c) => c.id === volumeId)),
    );
    let triggerTimer: number | undefined;
    let pressure = 0;
    function stopPressure() {
        editor?.adjustOpacity(0);
        clearTimeout(triggerTimer);
        pressure = 0;
    }
    function changeVolume(step: number) {
        const c = volumeChannel ?? (current && channel(current));
        if (!c) return;
        const percent = Math.max(0, Math.min(100, c.percent + step));
        if (percent !== c.percent) adjust(c, { percent });
    }
    function nativePressure(value: number) {
        if (editor) {
            editor.adjustOpacity(hidden || picker || popup.open || !document.hasFocus() ? 0 : value);
            return;
        }
        if (!value || hidden || !document.hasFocus() || popup.open || picker) {
            stopPressure();
            return;
        }
        const c = volumeChannel ?? (current && channel(current));
        if (!c || !main.contains(document.activeElement)) return;
        pad = true;
        pointer = false;
        const continuing = Math.sign(value) === Math.sign(pressure);
        pressure = value;
        if (continuing) return;
        clearTimeout(triggerTimer);
        const opening = epoch;
        function step(first = false) {
            const selected = volumeChannel ?? (current && channel(current));
            if (
                !pressure ||
                opening !== epoch ||
                hidden ||
                !document.hasFocus() ||
                selected?.id !== c?.id
            ) {
                stopPressure();
                return;
            }
            changeVolume(Math.sign(pressure));
            triggerTimer = window.setTimeout(
                step,
                first ? 260 : 190 - 16 * Math.abs(pressure),
            );
        }
        step(true);
    }
    function focusChanged(e: FocusEvent) {
        stopPressure();
        const t = e.target as HTMLElement;
        if (t.closest("footer")) return;
        volumeId = t.closest<HTMLElement>(".volume")?.dataset.channel;
        if (main?.contains(t)) lastMain = t;
        activeId = t.closest<HTMLElement>("[data-id]")?.dataset.id ?? "";
    }
    function input(key: string, fromPad = false) {
        const before = document.activeElement;
        const previousTab = tab;
        dispatchInput(key, fromPad);
        if (key.startsWith("Arrow") && before !== document.activeElement || previousTab !== tab)
            cue("selection");
    }
    function dispatchInput(key: string, fromPad: boolean) {
        if (hidden) {
            if (!native) show();
            return;
        }
        const focused = document.activeElement as HTMLElement;
        if (popup.open || picker) {
            if (key === "Escape") back();
            else if (key === "Enter") focused.click();
            else if (key.startsWith("Arrow"))
                move(
                    popup.open ? popup : document.querySelector(".menu")!,
                    key,
                );
            return;
        }
        if (updates?.scrollNotes(key) || mouseMode?.handleKey(key) || gallery?.handleKey(key) || (key!=="Escape" && editor?.handleKey(key))) return;
        if (key === "Escape") {
            back();
            return;
        }
        if (key === "PageUp" || key === "PageDown") {
            changeTab(tab + (key === "PageUp" ? -1 : 1));
            return;
        }
        if (fromPad && key === "Enter" && focused.matches(".profileName")) {
            go("Profile name");
            return;
        }
        const volume = focused.closest(".volume");
        if (key === "Enter") {
            (
                volume?.querySelector<HTMLButtonElement>(".speaker") ?? focused
            ).click();
            return;
        }
        if (key === "x" && !page) {
            const t = current ?? (tab === 0 ? game : null);
            if (t) go("Window options", t);
            return;
        }
        if (current && key === "y") {
            const c = channel(current);
            if (c) adjust(c, { muted: !c.muted });
            return;
        }
        if (key === "y" && tab === 0 && !page && game) {
            if (session.demo) notify("Steam Overlay · Demo");
            else if (session.steam) act(game, "steam");
        }
        if (!key.startsWith("Arrow")) return;
        if (fromPad && (key === "ArrowLeft" || key === "ArrowRight")) {
            const strip = focused.closest(".strip");
            if (strip) {
                const row = Array.from(
                    strip.querySelectorAll<HTMLElement>(
                        "button:not(:disabled)",
                    ),
                );
                const idx = volume ? 0 : row.indexOf(focused);
                row[idx + (key === "ArrowRight" ? 1 : -1)]?.focus();
            } else move(document.querySelector("article")!, key);
            return;
        }
        if (tab === 1 && !page && main.contains(focused)) {
            if (key === "ArrowLeft" || key === "ArrowRight") {
                if (focused.closest(".recentActions")) {
                    move(main, key);
                    return;
                }
                const c = current && channel(current);
                if (c)
                    adjust(c, {
                        percent: Math.min(
                            100,
                            Math.max(
                                0,
                                c.percent + (key === "ArrowLeft" ? -1 : 1),
                            ),
                        ),
                    });
                return;
            }
            const rows = [
                ...main.querySelectorAll<HTMLElement>(
                    ".switch,.recentActions button:first-child,.advanced",
                ),
            ];
            const anchor =
                focused
                    .closest(".card")
                    ?.querySelector<HTMLElement>(".switch") ??
                focused
                    .closest(".recentActions")
                    ?.querySelector<HTMLElement>("button") ??
                focused;
            const idx = rows.indexOf(anchor);
            const next = rows[idx + (key === "ArrowUp" ? -1 : 1)];
            if (next) {
                next.focus();
                next.closest(".card")?.scrollIntoView({ block: "nearest" });
                return;
            }
        }
        const slider = volume?.querySelector<HTMLInputElement>(
            'input[type="range"]',
        );
        if (slider && (key === "ArrowLeft" || key === "ArrowRight")) {
            slider.value = String(
                +slider.value + (key === "ArrowLeft" ? -1 : 1),
            );
            slider.dispatchEvent(new Event("input", { bubbles: true }));
            return;
        }
        move(document.querySelector("article")!, key);
    }
    function keydown(e: KeyboardEvent) {
        cancelPad();
        if (guidePrompt) {
            e.preventDefault();
            if (e.key === "Escape") hide("escape");
            return;
        }
        pad = false;
        if (
            e.target instanceof HTMLInputElement &&
            e.target.type === "text" &&
            !["Escape", "ArrowDown", "ArrowUp"].includes(e.key)
        ) {
            if (e.key === "Enter" && !e.isComposing) renameProfile();
            return;
        }
        if (e.altKey || e.metaKey || e.ctrlKey) return;
        pointer = false;
        if (e.key === "F9") {e.preventDefault();recover();return;}
        if (e.key === "F8" && native) {
            desktop.exit();
            return;
        }
        if (
            ["Enter", "Escape", "PageUp", "PageDown", "x", "y"].includes(
                e.key,
            ) ||
            e.key.startsWith("Arrow")
        ) {
            e.preventDefault();
            if (!e.repeat || e.key.startsWith("Arrow")) input(e.key);
        }
    }
    let onRelease: (() => void) | undefined;
    function cancelPad() {
        stopPressure();
        clearTimeout(repeat);
        onRelease = undefined;
    }
    const activationLabels = {
        guide: "Guide",
        chord: "View + Menu",
        off: "Off",
    };
    type Activation = keyof typeof activationLabels;
    const storedKey = localStorage.getItem("controller.activation");
    let activation = $state<Activation>(
        storedKey === "off" || storedKey === "chord" ? storedKey : "guide",
    );
    let swapAB = $state(localStorage.getItem("controller.swapAB") === "true");
    let swapXY = $state(localStorage.getItem("controller.swapXY") === "true");
    const thresholds = [8000, 12000, 16000, 19000, 22000, 25000, 28000];
    const limits = [500, 1000, 1500, 2000, 2500, 3000];
    function storedChoice(name: string, choices: number[], fallback: number) {
        const value = Number(localStorage.getItem(name));
        return choices.includes(value) ? value : fallback;
    }
    let deadzone = $state(storedChoice("controller.deadzone", thresholds, 19000));
    let holdMs = $state(storedChoice("controller.holdMs", limits, 2000));
    let updatingKey = $state(false);
    async function setActivation(key: Activation, zone = deadzone, limit = holdMs) {
        if (updatingKey) return;
        updatingKey = true;
        try {
            if (native && !(await invoke<boolean>("configure_controls", { settings: { key, deadzone: zone, holdMs: limit } })) && key !== "off")
                notify("Start with --guide to enable controller shortcuts");
            localStorage.setItem("controller.activation", key);
            localStorage.setItem("controller.deadzone", String(zone));
            localStorage.setItem("controller.holdMs", String(limit));
            deadzone = zone;
            holdMs = limit;
            activation = key;
        } catch (error) {
            notify(error);
        } finally {
            updatingKey = false;
        }
    }
    function toggleButtons(pair: "AB" | "XY") {
        const next = !(pair === "AB" ? swapAB : swapXY);
        localStorage.setItem("controller.swap" + pair, String(next));
        if (pair === "AB") swapAB = next;
        else swapXY = next;
    }
    function mappedButton(key: string) {
        if (swapAB && (key === "A" || key === "B")) return key === "A" ? "B" : "A";
        if (swapXY && (key === "X" || key === "Y")) return key === "X" ? "Y" : "X";
        return key;
    }
    function controller(physical: string | null) {
        if (guidePrompt) return;
        const key = physical === "Enter" || physical === "Escape"
            ? (mappedButton("A") === "A" ? physical : physical === "Enter" ? "Escape" : "Enter")
            : physical === "x" || physical === "y"
                ? mappedButton(physical.toUpperCase()).toLowerCase()
                : physical;
        if(key==="F9" && !hidden){recover();return;}
        const pendingRelease = onRelease;
        cancelPad();
        if (key === null || hidden || !document.hasFocus()) return;
        if (key === "") {
            pendingRelease?.();
            return;
        }
        if (
            key === "Enter" ||
            key === "Escape" ||
            (key === "y" && tab === 0 && !page)
        ) {
            pointer = false;
            pad = true;
            const element = document.activeElement;
            const opening = epoch,
                route = page,
                section = tab,
                dialog = popup.open,
                menu = picker;
            const targetId = game?.id;
            onRelease = () => {
                if (
                    opening !== epoch ||
                    route !== page ||
                    section !== tab ||
                    dialog !== popup.open ||
                    menu !== picker ||
                    element !== document.activeElement ||
                    !element?.isConnected ||
                    targetId !== game?.id
                )
                    return;
                input(key, true);
            };
            return;
        }
        const started = performance.now();
        function run(key: string) {
            if (hidden || !document.hasFocus()) return;
            pointer = false;
            pad = true;
            input(key, true);
            if (key.startsWith("Arrow")) {
                const time = performance.now() - started;
                repeat = window.setTimeout(
                    () => run(key),
                    time < 45 ? 290 : 145,
                );
            }
        }
        run(key);
    }
    let buildVersion = $state(native ? "" : "Browser demo");
    onMount(() => {
        if (native) void invoke<string>("build_version").then(version => {
            buildVersion = version === "0.0.0" ? "Unversioned build" : `v${version}`;
        }).catch(() => { buildVersion = "Version unavailable"; });
        const time = () =>
            (clock = new Date().toLocaleTimeString(undefined, {
                hour: "numeric",
                minute: "2-digit",
            }));
        time();
        Object.assign(window, {
            nativeShow: show,
            nativeGuidePrompt,
            nativeAccessHold,
            nativeFocusConfirmed,
            nativeAutomation,
            nativeHidden: markHidden,
            nativeOutside,
            nativeKey: controller,
            nativePadChanged: refresh,
            nativePressure,
            nativeMouse: () => {
                pad = false;
            },
        });
        if (native) {
            invoke("dismiss_on_click", {enabled: dismissOutside}).catch(notify);
            invoke("configure_sounds", { settings: $state.snapshot(sounds) }).catch(notify)
                .then(() => invoke("ready", { panel: panelInfo(), placement: placementValue(), settings: { key: activation, deadzone, holdMs } })).catch(notify);
        } else show();
        const interval = setInterval(() => {
            time();
            // A stream can end while the panel stays visible on another display.
            if (native && !writing.size && !popup.open)
                void refresh(document.hasFocus() ? 'all' : 'windows');
        }, 3000);
        return () => {
            stopPressure();
            clearInterval(interval);
            clearTimeout(repeat);
        };
    });
</script>

<svelte:window
    onblur={() => {
        cancelPad();
        windowFocused = false;
    }}
    onfocus={() => (windowFocused = true)}
    onpointermove={(e) => {
        if (!native && (e.movementX || e.movementY)) pad = false;
    }}
    onwheel={() => (pad = false)}
    onkeydown={keydown}
    onfocusin={focusChanged}
    onpointerdown={(e) => {
        cancelPad();
        pad = false;
        pointer = true;
        if (!(e.target as Element).closest(".profile,.menu")) picker = false;
    }}
/>
{#snippet hint(key: string)}<kbd class:trigger={key === "LT" || key === "RT"}>
        {pad ? mappedButton(key) : (names[key] ?? key)}
    </kbd>{/snippet}
{#snippet shield(value: boolean | null)}
    {#if value !== false}<span
            class="shield"
            title={value ? "Running as administrator" : "Privileges unknown"}
        >
            {#if value}<ShieldCheck />{:else}<ShieldQuestion />{/if}
        </span>{/if}
{/snippet}
{#snippet slider(c: Channel, label: string, compact = false)}
    <Volume
        channel={c}
        {label}
        {compact}
        setLevel={(percent) => adjust(c, { percent })}
        mute={() => adjust(c, { muted: !c.muted })}
    />
{/snippet}
{#snippet arrow()}<ChevronRight />{/snippet}
{#snippet setting(name: string, value = "")}
    <button class="row" onclick={() => go(name)}>
        <Settings />{name}<small>{value}</small>{@render arrow()}
    </button>
{/snippet}
<article
    class:pointer
    class:pad
    class:hidden={hidden && !native}
    data-hidden={hidden}
    style={themeCss(appearance)}
    class:themed={!recovery && !!(assigned || draft)}
    class:light={lightSurfaces(appearance.colors)}
    class:reduceMotion
    style:--scale={recovery ? 1 : profile.scale / 100}
>
    <header>
        <span class="appGlyph" role="img" aria-label="Game Session Overlay"></span>{@render shield(
            session.elevated,
        )}
        <button
            class="profile"
            aria-expanded={picker}
            onclick={() => {
                picker = !picker;
                if (picker) focusFirst(".menu");
            }}
        >
            <span title={profile.name}>{profile.name}</span><ChevronDown />
        </button>
        {#if picker}<div class="menu">
                {#each profiles.profiles as p}<button
                        onclick={() => choose(p.name)}
                    >
                        {p.name}{#if profile === p}<Check />{/if}
                    </button>{/each}
                <button onclick={() => changeTab(2)}>
                    Manage profiles <ChevronRight />
                </button>
            </div>{/if}
        {#if session.controller}<span
                class="battery"
                class:danger={session.controller.Level === "Low" || session.controller.Level === "Empty"}
                role="img"
                aria-label={"Controller · " + batteryHint}
                title={batteryHint}
            >
                <Gamepad2 />{session.controller.Level ?? ""}
            </span>{/if}
        <time>{clock}</time>
    </header>
    <nav>
        <button onclick={() => changeTab(tab - 1)}>{@render hint("LB")}</button>
        {#each tabs as name, i}<button
                class:active={tab === i}
                onclick={() => changeTab(i)}
            >
                {name}
            </button>{/each}
        <button onclick={() => changeTab(tab + 1)}>{@render hint("RB")}</button>
    </nav>
    {#if page}<div class="crumb">
            <button aria-label="Back" onclick={() => back()}>
                <ArrowLeft />
            </button>{#each trail as t, i}<button onclick={() => back(i, true)}>
                    {t.page || tabs[tab]}
                </button>{/each}
            {#if updates?.inDetails()}<button onclick={() => back()}>About</button>{/if}
        </div>{/if}
    <main bind:this={main}>
        {#key tab + page}
            <div
                class="screen"
                class:slideTab
                class:detail={!!page}
                class:home={!page && !tab}
            >
                {#if page === "Window options" && target}
                    {@const t = target}
                    <div class="banner" class:art={game === t} style:--game-art={game === t ? banner : undefined}>
                        <h2>{appName(t)} {@render shield(t.elevated)}</h2>
                        <small>
                            {t.minimized
                                ? "Minimized"
                                : t === game
                                  ? "Current game"
                                  : t.maximized
                                    ? "Maximized"
                                    : "Running"} · {t.process}
                        </small>
                    </div>
                    {#if t.elevated && session.elevated === false}<p>
                            Some window actions may require administrator
                            approval.
                        </p>
                        {#if !session.demo && !launcherFor(t) && t.process.toLowerCase() !== "explorer.exe"}
                            <button class="row" disabled={restarting} onclick={() => restartAccess(t.id)}>
                                <ShieldCheck />Restart as administrator
                            </button>
                        {/if}
                    {/if}
                    {#if channel(t)}{@render slider(
                            channel(t)!,
                            "App volume",
                        )}{/if}
                    <button class="row" onclick={() => go("Advanced mixer")}>
                        <Headphones />Audio sessions<ChevronRight />
                    </button>
                    <h3>Window</h3>
                    <button class="row" onclick={() => act(t, "park")}>
                        <MousePointer2 />Move cursor to corner
                    </button>
                    <button class="row" onclick={() => act(t, "bring")}>
                        <Monitor />Move to this display
                    </button>
                    <div class="pair">
                        <button
                            onclick={() =>
                                act(t, t.minimized ? "restore" : "minimize")}
                        >
                            <Minus />{t.minimized ? "Restore" : "Minimize"}
                        </button><button
                            onclick={() =>
                                act(t, t.maximized ? "restore" : "maximize")}
                        >
                            <Maximize />{t.maximized ? "Restore" : "Maximize"}
                        </button>
                    </div>
                    <button
                        class="row"
                        onclick={() => act(t, t.pinned ? "unpin" : "pin")}
                    >
                        <Pin />Always on top<small>
                            {t.pinned ? "On" : "Off"}
                        </small>
                    </button>
                    <button class="row" onclick={() => go("Window details")}>
                        <Info />Window details<ChevronRight />
                    </button>
                    <h3>Session</h3>
                    <button
                        class="row danger"
                        onclick={() =>
                            ask("Close " + t.title + "?", () =>
                                act(t, "close"),
                            )}
                    >
                        <X />Close window…
                    </button>
                {:else if page === "Keyboard"}
                    {#if !hidden}
                        <KeyboardPanel destination={list.find(t => t.id === session.opening)?.title} send={typeText} fallback={() => launch("Keyboard")} />
                    {/if}
                {:else if page === "Screenshots"}
                    {#if !hidden}
                        <Gallery bind:this={gallery} token={openingToken} right={profile.side === "Right"} {ask} demo={session.demo} capture={() => launch("Screenshot")} />
                    {/if}
                {:else if page === "Media sources"}
                    <h2>Media sources</h2>
                    <button class="row" onclick={() => chooseSource(null)}>
                        <Music />Follow Windows{#if !selectedSource}<Check
                            />{/if}
                    </button>
                    <h3>Available players</h3>
                    {#each sourceOptions as source (source.session_id)}
                        <button
                            class="row"
                            onclick={() => chooseSource(source.session_id)}
                        >
                            {#if source.playing}<Play />{:else}<Music />{/if}
                            <span class="recentTitle">
                                <b>{source.title}</b><small>
                                    {source.artist}
                                </small>
                            </span>
                            {#if selectedSource === source.session_id}<Check
                                />{/if}
                        </button>
                    {:else}<p>No players found</p>{/each}
                {:else if page === "Recent windows"}
                    <h2>Recent windows</h2>
                    {#each recent as t, i (t.id)}
                        <button class="row" onclick={() => act(t, "focus")}>
                            <Brand name={t.process.toLowerCase()} />
                            <span class="recentTitle">
                                <b>{appName(t)}</b>
                                {#if t.minimized}<small>Minimized</small>
                                {:else if t.title !== appName(t)}<small>
                                        {t.title}
                                    </small>{/if}
                            </span>
                            {#if !i}<small>Previous</small>{/if}
                        </button>
                    {:else}
                        <p>No other recent windows are available.</p>
                        <button class="row" onclick={() => back()}>
                            <ArrowLeft />Back to apps
                        </button>
                    {/each}
                {:else if page === "Window details" && target}
                    <h2>{page}</h2>
                    <p>{target.title}</p>
                    <p>{target.process} · PID {target.pid}</p>
                    {#each [["Application", target.elevated], ["Overlay", session.elevated]] as [name, elevated]}<p>
                            {name} · {elevated === null
                                ? "Unknown"
                                : elevated
                                  ? "Administrator"
                                  : "Standard"}
                        </p>{/each}
                    <button onclick={() => back()}>Back</button>
                {:else if page === "Audio output"}
                    <h2>{page}</h2>
                    {#if playbackDevices?.master}
                        {@render slider(
                            playbackDevices.master,
                            "Windows volume",
                        )}
                    {/if}
                    <h3>Game and media</h3>
                    {#each playbackDevices?.devices ?? [] as device (device.id)}
                        {@const gameOutput =
                            playbackDevices?.defaults.game === device.id}
                        {@const mediaOutput =
                            playbackDevices?.defaults.media === device.id}
                        <button
                            class="row"
                            aria-pressed={gameOutput && mediaOutput}
                            onclick={() => changeOutput({id: device.id})}
                        >
                            <Headphones />{device.name}
                            {#if gameOutput && mediaOutput}<Check />
                            {:else if gameOutput || mediaOutput}<small>
                                    {gameOutput ? "Game" : "Media"}
                                </small>{/if}
                        </button>
                    {:else}
                        <p>No playback devices available</p>
                    {/each}
                    <button
                        class="row"
                        onclick={() =>
                            trail.at(-1)?.page === "Advanced mixer"
                                ? back()
                                : go("Advanced mixer")}
                    >
                        <SlidersHorizontal />Advanced mixer<ChevronRight />
                    </button>
                    <button
                        class="row"
                        onclick={() => launch("Sound settings")}
                    >
                        <Headphones />Windows sound settings<ChevronRight />
                    </button>
                {:else if page === "Advanced mixer"}
                    <h2>{page}</h2>
                    <button
                        class="row"
                        onclick={() =>
                            trail.at(-1)?.page === "Audio output"
                                ? back()
                                : go("Audio output")}
                    >
                        <Headphones />Audio output<small>
                            {outputName ?? "Choose"}
                        </small><ChevronRight />
                    </button>
                    {#if playbackDevices?.master}
                        {@render slider(
                            playbackDevices.master,
                            "Windows volume",
                        )}
                    {/if}
                    {#each mixer.channels as c (c.id)}
                        {@const t = list.find((t) => t.pid === c.pid)}
                        {@render slider(
                            c,
                            t
                                ? appName(t)
                                : c.pid
                                  ? "Process " + c.pid
                                  : "System sounds",
                        )}
                    {:else}<p>No active audio sessions</p>{/each}
                    <button
                        class="row"
                        onclick={() => launch("Sound settings")}
                    >
                        <Headphones />Windows sound settings<ChevronRight />
                    </button>
                {:else if page === "Display details"}
                    {#if !hidden}<DisplayDetails demo={session.demo} token={openingToken} {ask} />{/if}
                {:else if page === "Guide display"}
                    <h2>Guide display</h2>
                    <p>
                        Choose where Guide opens the overlay for this profile.
                        The game stays on its own display.
                    </p>
                    {#each Object.keys(displays) as key}
                        {@const option = key as keyof typeof displays}
                        <button
                            class="row"
                            onclick={() => {
                                if (option === "priority") {
                                    go("Priority list");
                                    return;
                                }
                                profile.placement = option;
                                save();
                                back();
                            }}
                        >
                            <Monitor />{displays[
                                option
                            ]}{#if placement === option}<Check />{/if}
                        </button>
                    {/each}
                {:else if page === "Profile name"}
                    {#if !hidden}
                        <KeyboardPanel local destination="Profile name" limit={24}
                            send={useProfileName} fallback={() => back()} />
                    {/if}
                {:else if page === "Edit profile"}
                    <h2>Edit profile</h2>
                    <h3>Name</h3>
                    <div class="pair nameEditor">
                        <input
                            class="profileName"
                            type="text"
                            aria-label="Profile name"
                            maxlength="24"
                            bind:value={profileName}
                        />
                        <button class="nameKeyboard" aria-label="Open name keyboard"
                            title="Open name keyboard" onclick={() => go("Profile name")}><Keyboard /></button>
                        <button data-rename onclick={renameProfile}><Check />Rename</button>
                    </div>
                    <h3>Playback</h3>
                    <button class="row" data-playback onclick={() => go("Audio output")}>
                        <Headphones />Audio output<small>
                            {outputName ?? "Choose"}
                        </small><ChevronRight />
                    </button>
                    <button
                        class="row"
                        disabled={!playbackDevices?.master}
                        onclick={rememberAudio}
                    >
                        <Plus />Save current output and volume
                    </button>
                    {#if profile.output}
                        {@const saved = profile.output}
                        <p>{saved.name} · {saved.volume}%</p>
                        <div class="pair">
                            <button
                                data-apply-audio
                                disabled={!playbackDevices || changingOutput}
                                onclick={() =>
                                    ask(
                                        "Use " +
                                            saved.name +
                                            " at " +
                                            saved.volume +
                                            "%?",
                                        () =>
                                            changeOutput({ id: saved.id, level: saved.volume }),
                                    )}
                            >
                                Apply audio
                            </button>
                            <button
                                onclick={() => {
                                    delete profile.output;
                                    save();
                                }}
                            >
                                Forget audio
                            </button>
                        </div>
                    {/if}
                    {#if lastAudio}
                        {@const applied = lastAudio}
                        <button
                            class="row"
                            data-undo-audio
                            disabled={!playbackDevices || changingOutput}
                            onclick={() => ask(
                                "Undo audio from " + applied.name + "?",
                                () => changeOutput({undo: applied.undo}),
                                "Restore",
                                "Cancel",
                                describeUndo(applied.undo, playbackDevices),
                            )}
                        >
                            <Undo2 />Undo profile audio<small title={applied.name}>{applied.name}</small>
                        </button>
                    {/if}
                    <h3>Layout</h3>
                    <button class="row" onclick={() => go("Guide display")}>
                        <Monitor />Guide display<ChevronRight />
                    </button>
                    <button class="row" onclick={() => go("Quick access")}>
                        <SlidersHorizontal />Quick access<ChevronRight />
                    </button>
                {:else if page === "Quick access"}
                    <h2>Quick access</h2>
                    <p>Choose and reorder shortcuts for {profile.name}.</p>
                    {#each quick as item, index (item)}
                        <div class="priorityRow">
                            <small>{index + 1}</small><span>
                                {item === "Steam" ? "Steam Big Picture" : item}
                            </span>
                            <button
                                aria-label={"Move " + item + " up"}
                                disabled={index === 0}
                                onclick={() => moveQuick(index, -1)}
                            >
                                <ArrowUp />
                            </button>
                            <button
                                aria-label={"Move " + item + " down"}
                                disabled={index === quick.length - 1}
                                onclick={() => moveQuick(index, 1)}
                            >
                                <ArrowDown />
                            </button>
                            <button
                                aria-label={"Hide " + item}
                                onclick={() =>
                                    editQuick(
                                        quick.filter((v) => v !== item),
                                        index,
                                    )}
                            >
                                <Minus />
                            </button>
                        </div>
                    {:else}<p>No shortcuts selected</p>{/each}
                    {#each shortcuts.filter((s) => !quick.includes(s)) as item (item)}
                        <button
                            class="row"
                            onclick={() =>
                                editQuick([...quick, item], quick.length)}
                        >
                            <Plus />{item === "Steam"
                                ? "Steam Big Picture"
                                : item}
                        </button>
                    {/each}
                    <button
                        class="row"
                        onclick={() => editQuick(shortcuts.slice(0, 2), 0)}
                    >
                        <RefreshCw />Restore defaults
                    </button>
                    <h3>Launcher</h3>
                    <button class="row" onclick={() => go("Playnite location")}>
                        <Brand name="playnite" />Playnite location<small>{chosenPlaynite ? "Custom" : "Automatic"}</small><ChevronRight />
                    </button>
                {:else if page === "Playnite location"}
                    {#if !hidden}
                        <PlayniteLocation bind:this={locationPicker} token={openingToken} demo={session.demo} elevated={session.elevated} selected={chosenPlaynite} {ask} save={savePlaynite} />
                    {/if}
                {:else if page === "Priority list"}
                    <h2>Priority list</h2>
                    <p>
                        Guide uses the first available display. The game stays
                        where it is.
                    </p>
                    {#if placement !== "priority"}
                        <button
                            class="row"
                            onclick={() => changeOrder([...priorities])}
                        >
                            <Check />Use this order
                        </button>
                    {/if}
                    {#each priorities as item, index (item.id)}
                        {@const display = currentDisplay(item)}
                        {@const label = display?.name ?? item.name}
                        {@const offline = monitors && !display && !candidates.some(c => c.id === item.id)}
                        <div class="priorityRow">
                            <small>{index + 1}</small><span title={label}>
                                {label}{offline ? " (offline)" : ""}
                            </span>
                            <button
                                aria-label={"Move " + label + " up"}
                                disabled={index === 0}
                                onclick={() => shiftRule(index, -1)}
                            >
                                <ArrowUp />
                            </button>
                            <button
                                aria-label={"Move " + label + " down"}
                                disabled={index === priorities.length - 1}
                                onclick={() => shiftRule(index, 1)}
                            >
                                <ArrowDown />
                            </button>
                            <button
                                aria-label={"Remove " + label}
                                onclick={async () => {
                                    changeOrder(
                                        priorities.filter(
                                            (r) => r.id !== item.id,
                                        ),
                                    );
                                    await focusFirst();
                                }}
                            >
                                <Minus />
                            </button>
                        </div>
                    {/each}
                    <p>Fallback · Primary display</p>
                    <h3>Add a priority</h3>
                    {#if monitors === undefined}
                        <p role="status">Checking displays…</p>
                    {:else if monitors === null}
                        <p role="status">Display list unavailable. Retrying…</p>
                    {/if}
                    {#each [...(monitors ?? []), ...candidates].filter((c) => !priorities.some((r) => r.id === c.id)) as item (item.id)}
                        <button
                            class="row"
                            onclick={async () => {
                                changeOrder([item, ...priorities]);
                                await tick();
                                main.querySelector<HTMLButtonElement>(
                                    ".priorityRow button:not(:disabled)",
                                )?.focus();
                            }}
                        >
                            <Plus />{item.name}
                        </button>
                    {:else}<p>All available choices are in the list.</p>{/each}
                {:else if page === "Appearance"}
                    {#if !hidden}
                        {#key profile.name}
                        <Appearance bind:this={editor} {pad} {swapXY} original={assigned ?? themeDefaults(profile.accent)}
                            bank={themes} preview={value=>draft=value} apply={applyTheme}
                            remove={removeTheme} cancel={()=>back()} {ask} {notify}
                            demo={session.demo} token={openingToken}/>
                        {/key}
                    {/if}
                {:else if page === "Mouse Mode"}
                    {#if !hidden}<MouseMode bind:this={mouseMode} {native} token={openingToken} {swapAB} {swapXY} />{/if}
                {:else if page === "Controller shortcuts"}
                    <h2>Controller shortcuts</h2>
                    <h3>Open and hide</h3>
                    {#each Object.entries(activationLabels) as [value, label]}
                        <button class="row" aria-pressed={activation === value}
                            onclick={() => setActivation(value as Activation)}>
                            {label}
                            {#if activation === value}<Check />{/if}
                        </button>
                    {/each}
                    {#if activation !== "off"}
                        <button class="row" onclick={() => setActivation(activation, deadzone, limits[(limits.indexOf(holdMs) + 1) % limits.length])}>
                            Maximum hold<small>{holdMs / 1000} s</small>
                        </button>
                    {/if}
                    <p>Ctrl + Alt + F10 also opens the overlay.</p>
                    <button class="row" onclick={() => setActivation(activation, thresholds[(thresholds.indexOf(deadzone) + 1) % thresholds.length])}>
                        Stick deadzone<small>{Math.round(deadzone / 32767 * 100)}%</small>
                    </button>
                    <button class="row" onclick={() => go("Mouse Mode")}>
                        <MousePointer2 />Mouse Mode<small>Test</small><ChevronRight />
                    </button>
                    <h3>Button layout</h3>
                    <button class="row" aria-pressed={swapAB} onclick={() => toggleButtons("AB")}>
                        Swap A and B<small>{swapAB ? "B selects" : "A selects"}</small>
                    </button>
                    <button class="row" aria-pressed={swapXY} onclick={() => toggleButtons("XY")}>
                        Swap X and Y<small>{swapXY ? "Y options" : "X options"}</small>
                    </button>
                {:else if page === "About"}
                    {#if !hidden}
                        <Updates bind:this={updates} token={openingToken} version={buildVersion} demo={session.demo} {notify} {ask} />
                    {/if}
                {:else if page === "Navigation sounds"}
                    <h2>Navigation sounds</h2>
                    <button class="row" aria-pressed={sounds.enabled} onclick={() => toggleSound("enabled")}>
                        <Music />All sounds<small>{sounds.enabled ? "On" : "Off"}</small>
                    </button>
                    {#each cues as key}
                        <div class="cue">
                            <button class="row" aria-pressed={sounds[key]} onclick={() => toggleSound(key)}>
                                {cueLabels[key]}<small>{sounds[key] ? "On" : "Off"}</small>
                            </button>
                            <button disabled={!sounds.enabled || !sounds[key]} aria-label={"Preview " + cueLabels[key]}
                                onclick={() => cue(key)}><Play /></button>
                        </div>
                    {/each}
                {:else if page === "Preferences"}
                    <h2>{page}</h2>
                    <button class="row" onclick={() => go("Navigation sounds")}>
                        <Music />Navigation sounds<small>{sounds.enabled ? "On" : "Off"}</small><ChevronRight />
                    </button>
                    <button
                        class="row"
                        onclick={() => {
                            profile.scale = (
                                {
                                    100: 115,
                                    115: 130,
                                    130: 150,
                                    150: 100,
                                } as Record<number, number>
                            )[profile.scale];
                            save();
                        }}
                    >
                        Interface scale<small>{profile.scale}%</small>
                    </button>
                    <button
                        class="row"
                        onclick={() => {
                            profile.side =
                                profile.side === "Left" ? "Right" : "Left";
                            save();
                        }}
                    >
                        Panel side<small>{profile.side}</small>
                    </button>
                    <button class="row" aria-pressed={reduceMotion} onclick={toggleMotion}>
                        Reduce motion<small>{reduceMotion ? "Always" : "Follow Windows"}</small>
                    </button>
                    <button class="row" aria-pressed={dismissOutside} onclick={toggleDismiss}>
                        Dismiss on outside click<small>{dismissOutside ? "On" : "Off"}</small>
                    </button>
                    <h3>Windows</h3>
                    <button class="row" bind:this={startupButton}
                        aria-pressed={startWithWindows === null ? undefined : startWithWindows === "On"}
                        aria-busy={startupBusy}
                        onclick={() => checkStartup(
                            startWithWindows === null || startWithWindows === "Blocked"
                                ? undefined : startWithWindows === "Off"
                        )}>
                        Start with Windows<small>{startupBusy ? "Checking…" : startWithWindows === "Blocked" ? "Check again" : startWithWindows ?? "Retry"}</small>
                    </button>
                    {#if startupError}
                        <p role="alert">{startupError}</p>
                    {:else if startWithWindows === "Blocked"}
                        <p role="status">Windows disabled this shortcut. Enable it in Startup Apps to start at sign-in.</p>
                        <button class="row" onclick={() => {
                            startupButton?.focus();
                            void checkStartup(false);
                        }}><Trash2 />Remove startup shortcut</button>
                    {:else}
                        <p>Start hidden at sign-in. Use the tray icon to show the overlay or exit.</p>
                    {/if}
                {:else if page}
                    <h2>{page}</h2>
                    <button onclick={() => back()}>Back</button>
                {:else if tab === 0}
                    {#if game}
                        {@const t = game}
                        <button
                            class="hero art" style:--game-art={banner}
                            onclick={() => act(t, "focus")}
                        >
                            {#if launcher || session.demo || session.steam}<span
                                    class="store"
                                >
                                    <Brand name={launcher ?? "steam"} />
                                </span>{/if}
                            <strong use:fitTitle title={appName(t)}>
                                {appName(t)}
                            </strong>
                            <span>
                                <Play fill="currentColor" />{session.demo
                                    ? "Resume game"
                                    : "Resume"}
                            </span>{@render shield(t.elevated)}
                        </button>
                        <div class="pair hints">
                            <button onclick={() => go("Window options", t)}>
                                {@render hint("X")} Window options
                            </button>
                            {#if session.demo || session.steam}<button
                                    onclick={() => input("y")}
                                >
                                    {@render hint("Y")} Steam Overlay
                                </button>{/if}
                        </div>
                    {:else}<button
                            class="hero art"
                            onclick={() => changeTab(1)}
                        >
                            <strong>Choose a window</strong><span>
                                Running apps <ChevronRight />
                            </span>
                        </button>{/if}
                    <div class="pair separated" style:order={appearance.layout.indexOf("Tools")+1}>
                        <button onclick={() => go("Screenshots")}>
                            <Camera />Screenshot
                        </button><button onclick={() => go("Keyboard")}>
                            <Keyboard />Keyboard
                        </button>
                    </div>
                    <div class="strip separated" style:order={appearance.layout.indexOf("Audio")+1}>
                        {#if game && channel(game)}{@render slider(
                                channel(game)!,
                                session.demo ? "Game volume" : "App volume",
                            )}{:else}<button
                                onclick={() => go("Advanced mixer")}
                            >
                                <SlidersHorizontal />Volume mixer
                            </button>{/if}
                        <button
                            disabled={!mixer.microphone}
                            class:danger={mixer.microphone?.muted}
                            aria-label="Microphone"
                            title={mixer.microphone?.muted
                                ? "Unmute microphone"
                                : "Mute microphone"}
                            onclick={mic}
                        >
                            {#if mixer.microphone?.muted}<MicOff />{:else}<Mic
                                />{/if}
                        </button>
                        <button
                            aria-label="Audio output"
                            title="Audio output"
                            onclick={() => go("Audio output")}
                        >
                            <Headphones />
                        </button>
                    </div>
                    {#each [quick.slice(0, 2), quick.slice(2)] as group}
                        {#if group.length}
                            <div class="pair launch separated" style:order={appearance.layout.indexOf("Shortcuts")+1}>
                                {#each group as item (item)}
                                    <button onclick={() => launch(item)}>
                                        {#if item === "Playnite"}<Brand
                                                name="playnite"
                                            />Playnite
                                        {:else if item === "Steam"}<Brand
                                                name="steam"
                                            />Steam<br />Big Picture
                                        {:else if item === "Task View"}<Monitor
                                            />Task View
                                        {:else}<Gamepad2 />Game Bar{/if}
                                    </button>
                                {/each}
                            </div>
                        {/if}
                    {/each}
                    <div class="song separated" style:order={appearance.layout.indexOf("Media")+1}>
                        {#if media}<button
                                class="cover"
                                class:album={session.demo}
                                aria-label="Media sources"
                                title="Media sources"
                                onclick={mediaPicker}
                            >
                                {#if !session.demo}<Music />{/if}
                                <span class="sourceMark"><ChevronDown /></span>
                            </button>
                            <div>
                                <b>{media.title}</b><small>
                                    {media.artist}
                                </small>
                                <div class="pair">
                                    <button
                                        aria-label="Previous"
                                        disabled={media.can_previous === false}
                                        onclick={() => transport("previous")}
                                    >
                                        <SkipBack />
                                    </button>
                                    <button
                                        aria-label="Play or pause"
                                        disabled={media.can_toggle === false}
                                        onclick={() =>
                                            transport(
                                                media?.playing
                                                    ? "pause"
                                                    : "play",
                                            )}
                                    >
                                        {#if media.playing}<Pause />{:else}<Play
                                            />{/if}
                                    </button>
                                    <button
                                        aria-label="Next"
                                        disabled={media.can_next === false}
                                        onclick={() => transport("next")}
                                    >
                                        <SkipForward />
                                    </button>
                                </div>
                            </div>{:else}<button
                                class="row"
                                onclick={mediaPicker}
                            >
                                <Music />Media sources<ChevronRight />
                            </button>{/if}
                    </div>
                {:else if tab === 1}
                    <h2>Running apps <small>{list.length}</small></h2>
                    {#each list as t (t.id)}
                        {@const c = channel(t)}
                        <div class="card" data-id={t.id}>
                            <div class="top">
                                <button
                                    class="switch"
                                    onclick={() => act(t, "focus")}
                                >
                                    {#if t === game && (banner || session.demo)}
                                        <i class="thumb art" style:--game-art={banner}></i>
                                    {:else}
                                        <AppIcon id={t.id} name={t.process.toLowerCase()} demo={session.demo} />
                                    {/if}
                                    <span>
                                        <b>
                                            {appName(t)}
                                            {@render shield(t.elevated)}
                                        </b><small>
                                            {t.minimized
                                                ? "Minimized"
                                                : t === game
                                                  ? "Current game"
                                                  : t.process
                                                          .toLowerCase()
                                                          .startsWith(
                                                              "spotify",
                                                          ) && media
                                                    ? media.title +
                                                      " — " +
                                                      media.artist
                                                    : t.title}
                                        </small>
                                    </span>
                                    {#if c?.active && !c.muted && c.percent}<span
                                            class="meter"
                                            title="Audio active"
                                        >
                                            <i></i><i></i><i></i>
                                        </span>{/if}
                                </button>
                                <button
                                    aria-label={"Options for " + appName(t)}
                                    onclick={() => go("Window options", t)}
                                >
                                    <Ellipsis />
                                </button>
                            </div>
                            {#if c}{@render slider(
                                    c,
                                    appName(t) + " volume",
                                    true,
                                )}{/if}
                        </div>
                    {:else}<p>No windows available</p>{/each}
                    {#if recent.length}
                        <div class="pair separated recentActions">
                            <button
                                title={recent[0].title}
                                onclick={() => act(recent[0], "focus")}
                            >
                                <ArrowLeft />Previous window
                            </button>
                            <button onclick={() => go("Recent windows")}>
                                Recent<ChevronRight />
                            </button>
                        </div>
                    {/if}
                    <button
                        class="row advanced"
                        onclick={() => go("Advanced mixer")}
                    >
                        <SlidersHorizontal />Advanced mixer <ChevronRight />
                    </button>
                {:else}
                    <div class="between">
                        <h2>Profiles</h2>
                        <button onclick={addProfile}><Plus />New</button>
                    </div>
                    <div class="tiles">
                        {#each profiles.profiles as p (p.name)}<div>
                                <button
                                    class="tile art"
                                    onclick={() => choose(p.name)}
                                >
                                    <Monitor />{p.name}{#if p === profile}<Check
                                        />{/if}
                                </button><button
                                    class="remove"
                                    aria-label={"Delete " + p.name}
                                    disabled={profiles.profiles.length === 1}
                                    onclick={() => removeProfile(p.name)}
                                >
                                    <Trash2 />
                                </button>
                            </div>{/each}
                    </div>
                    {#if previousProfile}
                        {@const previous = previousProfile}
                        <button class="row" onclick={() => choose(previous, profiles.profiles, true)}>
                            <Undo2 />Undo profile switch<small title={previous}>{previous}</small>
                        </button>
                    {/if}
                    <button class="row" onclick={() => go("Edit profile")}>
                        <Settings />Edit profile<small>
                            {profile.name}
                        </small><ChevronRight />
                    </button>
                    <button class="row" onclick={() => go("Quick access")}>
                        <SlidersHorizontal />Quick access<ChevronRight />
                    </button>
                    <h3>Display</h3>
                    <button class="row" onclick={() => go("Display details")}>
                        <Monitor />Display details<small>HDR</small><ChevronRight />
                    </button>
                    <button class="row" onclick={() => go("Guide display")}>
                        <Monitor />Guide display<small>
                            {displays[placement]}
                        </small><ChevronRight />
                    </button>
                    <button class="row" onclick={() => go("Preferences")}>
                        <Monitor />Panel side<small>
                            {profile.side}
                        </small><ChevronRight />
                    </button>
                    <button class="row" onclick={() => go("Preferences")}>
                        <Scaling />Scale<small>
                            {profile.scale}%
                        </small><ChevronRight />
                    </button>
                    <h3>Controllers</h3>
                    <div class="row" title={session.controller ? batteryHint : undefined}>
                        <Gamepad2 />XInput<small>
                            {session.controller ? session.controller.Level ?? "Battery unavailable" : "Disconnected"}
                        </small>
                    </div>
                    <button class="row" onclick={() => go("Controller shortcuts")}>
                        <Gamepad2 />Controller shortcuts<small>{activationLabels[activation]}</small><ChevronRight />
                    </button>
                    <h3>Settings</h3>
                    {#if session.elevated === true && !session.demo}
                        <button class="row" disabled={restarting} onclick={() => restartAccess(null)}>
                            <ShieldCheck />Return to standard mode
                        </button>
                    {/if}
                    {@render setting("Appearance")}{@render setting(
                        "Preferences",
                    )}
                    <button class="row" onclick={() => go("About")}>
                        <Info />About<ChevronRight />
                    </button>
                    <button class="row" onclick={() => refresh()}>
                        <RefreshCw />Refresh devices
                    </button>
                    <button
                        class="row danger"
                        onclick={() =>
                            ask("Exit Game Session Overlay?", () =>
                                native ? desktop.exit() : hide(),
                            )}
                    >
                        <Power />Exit overlay…
                    </button>
                {/if}
            </div>
        {/key}
    </main>
    <footer>
        {#if mouseMode?.testingControls()}
            <span>{#if pad}{@render hint("A")} Click{:else}Mouse Mode test{/if}</span>
        {:else if pad && volumeChannel && !picker}
            <button
                onclick={() =>
                    volumeChannel &&
                    adjust(volumeChannel, { muted: !volumeChannel.muted })}
            >
                {@render hint("A")}{volumeChannel.muted ? "Unmute" : "Mute"}
            </button>
            <button
                aria-label="Decrease volume"
                onclick={() => changeVolume(-1)}
            >
                {@render hint("LT")} −
            </button>
            <button
                aria-label="Increase volume"
                onclick={() => changeVolume(1)}
            >
                {@render hint("RT")} +
            </button>
        {:else}
            <button
                onclick={() => {
                    if (current) act(current, "focus");
                    else
                        (lastMain?.isConnected
                            ? lastMain
                            : items(main)[0]
                        )?.click();
                }}
            >
                {@render hint("A")}{current ? "Switch" : "Select"}
            </button>
            {#if current}<button onclick={() => input("x")}>
                    {@render hint("X")}Options
                </button>{#if channel(current)}<button
                        onclick={() => input("y")}
                    >
                        {@render hint("Y")}{channel(current)?.muted
                            ? "Unmute"
                            : "Mute"}
                    </button>{/if}{/if}
        {/if}
        <button onclick={() => back()}>
            {@render hint("B")}{mouseMode?.testingControls() ? "Stop test" : tab || page ? "Back" : "Hide"}
        </button>
    </footer>
    {#if message}<aside role="status">{message}</aside>{/if}
    <dialog onclose={()=>{dialogOpen=popup.open;if(!popup.open)recovery=false}} bind:this={popup} aria-labelledby="dialog-title" aria-describedby={guidePrompt || detail ? "dialog-detail" : undefined}>
        {#if guidePrompt}
            <div class="guidePrompt">
                <h2 id="dialog-title"><ShieldCheck />Administrator access</h2>
                <p id="dialog-detail"><strong>{guidePrompt.name}</strong> is running as administrator. Restart the overlay with the same access. Windows will ask for permission.</p>
                <div role="status"><Gamepad2 />Hold Guide for 1 second</div>
                <small>Tap Guide to dismiss</small>
            </div>
        {:else}
        <h2 id="dialog-title">{modal}</h2>
        {#if detail}<p id="dialog-detail">{detail}</p>{/if}
        <div class="pair">
            <button onclick={() => popup.close()}>{declineLabel}</button><button
                class:danger={acceptLabel === "Confirm"}
                onclick={() => {
                    popup.close();
                    confirm();
                }}
            >
                {acceptLabel}
            </button>
        </div>
        {/if}
    </dialog>
    <div class="accessHold" bind:this={holdBanner} popover="manual" role="status" aria-live="polite">
        {#if accessHold}
            <ShieldCheck />
            {#if accessHold.phase === "cancelled"}
                Restart cancelled
            {:else if accessHold.phase === "starting"}
                {accessHold.elevated ? "Returning to standard mode…" : "Check the Windows permission prompt"}
            {:else}
                {accessHold.elevated ? "Hold Guide to return to standard mode" : "Hold Guide to run as administrator"}
            {/if}
            {#if accessHold.phase === "holding" || accessHold.phase === "starting"}
                <span class:full={accessHold.phase === "starting"}></span>
            {/if}
        {/if}
    </div>
</article>
