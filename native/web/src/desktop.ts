import { invoke, isTauri } from "@tauri-apps/api/core";
export const native = isTauri();
export type HideInput = "controllerBack" | "escape" | "footer" | "outsideClick" | "outsideEscape";
export interface Target {
    id: string;
    pid: number;
    title: string;
    process: string;
    gameLibrary?: boolean;
    elevated: boolean | null;
    minimized: boolean;
    maximized: boolean;
    pinned: boolean;
}
export type AccessOffer =
    | { kind: "elevate"; instance: string; window: string }
    | { kind: "return"; instance: string };
export interface Session {
    access?: AccessOffer | null;
    generation: number;
    demo: boolean;
    windows: Target[];
    foreground: string | null;
    opening?: string;
    recent?: string[];
    steam?: boolean;
    elevated: boolean | null;
    controller: {
        Slot: number;
        Source: "XInputWireless" | "WiredOrVirtual" | "Unknown" | "ReadFailed";
        Level: "Empty" | "Low" | "Medium" | "Full" | null;
    } | null;
}
export interface Channel {
    members?: string[];
    id: string;
    pid: number;
    percent: number;
    muted: boolean;
    active: boolean;
}
export interface Playback {
    devices: { id: string; name: string }[];
    defaults: { game: string; media: string };
    master: Channel | null;
}
export interface AudioUndo {
    previous: Playback["defaults"];
    output: string;
    level: { before: number; applied: number } | null;
}
export type RestoredAudio = "complete" | "keptVolume" | "keptOutputs";
export interface Mixer {
    channels: Channel[];
    microphone: { id: string; muted: boolean } | null;
}
export interface Media {
    can_toggle?: boolean;
    can_previous?: boolean;
    can_next?: boolean;
    session_id: string;
    title: string;
    artist: string;
    playing: boolean;
}
export type Transport = "play" | "pause" | "next" | "previous";
export type Operation =
    | "steam"
    | "gamebar"
    | "bring"
    | "focus"
    | "park"
    | "minimize"
    | "maximize"
    | "restore"
    | "pin"
    | "unpin"
    | "close";
export const desktop = {
    session: () => invoke<Session>("session"),
    act: (id: string, op: Operation, token: number) =>
        invoke("act", { id, op, token }),
    outputs: () => invoke<Playback>("playback_devices"),
    output: (expected: Playback["defaults"], id: string, token: number) =>
        invoke<void>("select_output", { expected, id, token }),
    applyAudio: (expected: Playback["defaults"], id: string, percent: number, token: number) =>
        invoke<{undo: AudioUndo | null; volumeConfirmed: boolean}>(
            "apply_profile_audio", { expected, id, percent, token },
        ),
    undoAudio: (undo: AudioUndo, token: number) =>
        invoke<RestoredAudio>("undo_profile_audio", { undo, token }),
    master: (
        id: string,
        change: { percent: number } | { muted: boolean },
        token: number,
    ) => invoke<Channel>("change_master", { id, change, token }),
    mixer: () => invoke<Mixer>("mixer"),
    set: (
        ids: string[],
        change: { percent: number } | { muted: boolean },
        token: number,
    ) => invoke<Channel>("change_volume", { ids, change, token }),
    mic: (id: string, muted: boolean, token: number) =>
        invoke<NonNullable<Mixer["microphone"]>>("microphone", {
            id,
            muted,
            token,
        }),
    sources: (token: number) => invoke<Media[]>("playback_sources", { token }),
    media: (
        token: number,
        request?: [string, Transport],
        selected: string | null = null,
    ) =>
        invoke<Media>("playback", {
            selected,
            request: request ?? null,
            token,
        }),
    hide: (token: number, input: HideInput) => invoke("conceal", { token, input }),
    exit: () => invoke("quit"),
};
export function fixture() {
    const windows = ["Northwind", "Spotify", "Discord"].map((title, index) => ({
        id: String(index),
        pid: index,
        title,
        process: title + ".exe",
        elevated: false,
        minimized: index === 2,
        maximized: false,
        pinned: false,
    }));
    return {
        session: {
            demo: true,
            windows,
            foreground: "0",
            opening: "0",
            recent: ["0", "2", "1"],
            generation: 0,
            elevated: false,
            controller: { Slot: 0, Source: "XInputWireless", Level: "Full" } as const,
        },
        mixer: {
            channels: [70, 40, 85, 52].map((percent, pid) => ({
                percent,
                pid,
                id: String(pid),
                muted: false,
                active: pid < 2,
            })),
            microphone: { id: "demo", muted: true },
        },
        media: {
            title: "Afterglow",
            artist: "Solstice",
            session_id: "demo",
            playing: true,
        },
    };
}
