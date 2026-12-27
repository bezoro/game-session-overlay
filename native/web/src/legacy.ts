import { invoke } from "@tauri-apps/api/core";
import type { Profile, Shortcut } from "./profiles";

type SourceProfile = {
    id: string;
    name: string;
    side: Profile["side"];
    scalePercent: number;
    outputId?: string | null;
    outputName?: string | null;
    volumePercent?: number | null;
};
type Previous = {
    settings: {
        guideXInputEnabled?: boolean | null;
        guideOpenMaxHoldMs?: number | null;
        deadzone?: number | null;
        soundFeedbackEnabled?: boolean | null;
        favoriteQuickActions?: string[] | null;
        panelSide?: Profile["side"] | null;
        uiScalePercent?: number | null;
    } | null;
    profiles: { profiles: SourceProfile[] } | null;
};
export type Preferences = {
    profiles: { active: string; profiles: Profile[] };
    activation: "guide" | "chord" | "off";
    deadzone: number;
    holdMs: number;
    sounds: { enabled: boolean };
};
const demoData: Previous = {
    settings: {
        guideXInputEnabled: false,
        guideOpenMaxHoldMs: 1600,
        deadzone: 18000,
        soundFeedbackEnabled: false,
        favoriteQuickActions: ["steam", "gamebar", "playnite"],
    },
    profiles: {
        profiles: [
            { id: "tv", name: "TV", side: "Left", scalePercent: 115 },
            {
                id: "desktop",
                name: "Desktop",
                side: "Right",
                scalePercent: 100,
            },
        ],
    },
};
const actions = new Map<string, Shortcut>([
    ["steam", "Steam"],
    ["playnite", "Playnite"],
    ["taskview", "Task View"],
    ["gamebar", "Game Bar"],
]);

export async function previousSettings(demo: boolean) {
    return demo ? demoData : invoke<Previous>("previous_settings");
}

// Import copies only. Existing profiles stay active, display identities need
// reassignment and saved audio presets never change Windows during import.
export function planImport(data: Previous, current: Preferences) {
    const s = data.settings;
    const source = data.profiles?.profiles ?? [
        {
            id: "settings",
            name: "Previous layout",
            side: s?.panelSide ?? "Left",
            scalePercent: s?.uiScalePercent ?? 100,
        },
    ];
    const names = new Set(
        current.profiles.profiles.map((p) => p.name.toLowerCase()),
    );
    const quick = Array.from(
        new Set(
            (s?.favoriteQuickActions ?? [...actions.keys()])
                .map((id) => actions.get(id))
                .filter((key): key is Shortcut => key !== undefined),
        ),
    );
    const copies = source.map((p) => {
        const base = p.name.trim();
        let name = base;
        for (let i = 1; names.has(name.toLowerCase()); i++)
            name = base + " (" + i + ")";
        names.add(name.toLowerCase());
        const profile: Profile = {
            name,
            scale: p.scalePercent,
            side: p.side,
            accent: p.id === "desktop" ? "#82cffc" : "#ffc038",
            quick: [...quick],
        };
        if (p.outputId && p.outputName && p.volumePercent != null)
            profile.output = {
                id: p.outputId,
                name: p.outputName,
                volume: p.volumePercent,
            };
        return profile;
    });
    const next: Preferences = {
        ...current,
        profiles: {
            active: current.profiles.active,
            profiles: [...current.profiles.profiles, ...copies],
        },
        activation:
            s?.guideXInputEnabled === false && current.activation === "guide"
                ? "off"
                : current.activation,
        deadzone: s?.deadzone ?? current.deadzone,
        holdMs: s?.guideOpenMaxHoldMs ?? current.holdMs,
        sounds: {
            ...current.sounds,
            enabled: s?.soundFeedbackEnabled ?? current.sounds.enabled,
        },
    };
    return { copies, next };
}

const backup = "previousSettings.backup.v1";
const keys = [
    "profiles.v1",
    "controller.activation",
    "controller.deadzone",
    "controller.holdMs",
    "navigation.sounds",
];
type Snapshot = (string | null)[];
const snapshot = () => keys.map((key) => localStorage.getItem(key));
export function hasBackup() {
    return localStorage.getItem(backup) !== null;
}

// Keep a single durable recovery point before changing any setting. Retain
// it on interruption or rollback failure. Never read storage keys from input.
function write(values: Snapshot) {
    if (
        !Array.isArray(values) ||
        values.length !== keys.length ||
        !values.every((v) => v === null || typeof v === "string")
    )
        throw new Error("Invalid settings backup.");
    keys.forEach((key, i) => {
        const value = values[i];
        if (value === null) localStorage.removeItem(key);
        else localStorage.setItem(key, value);
    });
}
export function applyImport(value: Preferences) {
    if (hasBackup()) throw new Error("Review the last import first.");
    const before = snapshot();
    localStorage.setItem(backup, JSON.stringify(before));
    try {
        write([
            JSON.stringify(value.profiles),
            value.activation,
            String(value.deadzone),
            String(value.holdMs),
            JSON.stringify(value.sounds),
        ]);
    } catch (error) {
        write(before);
        localStorage.removeItem(backup);
        throw error;
    }
}
export function finishImport(restore: boolean) {
    if (restore) {
        const current = snapshot();
        try {
            write(JSON.parse(localStorage.getItem(backup) ?? "null"));
        } catch (error) {
            write(current);
            throw error;
        }
    }
    localStorage.removeItem(backup);
}
