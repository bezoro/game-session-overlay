export const shortcuts = [
    "Playnite",
    "Steam",
    "Task View",
    "Game Bar",
] as const;
export type Shortcut = (typeof shortcuts)[number];
export type Profile = {
    quick?: Shortcut[];
    output?: { id: string; name: string; volume: number };
    name: string;
    side: "Left" | "Right";
    placement?: "primary" | "game" | "active" | "priority";
    priority?: { id: string; name: string }[];
    scale: number;
    accent: string;
    theme?: string;
};
export function defaults() {
    return {
        active: "Living room",
        profiles: [
            {
                name: "Living room",
                side: "Left",
                scale: 100,
                accent: "#ffc038",
            },
            { name: "Desktop", side: "Right", scale: 100, accent: "#82cffc" },
        ] as Profile[],
    };
}
export function load() {
    try {
        const data = JSON.parse(localStorage.getItem("profiles.v1") || "null");
        if (
            data?.profiles?.some((p: Profile) => p.name === data.active) &&
            data.profiles.every(
                (p: Profile) =>
                    ["primary", "game", "active", "priority"].includes(
                        p.placement ?? "primary",
                    ) &&
                    (p.priority === undefined ||
                        (Array.isArray(p.priority) &&
                            p.priority.every(
                                (r) =>
                                    typeof r?.id === "string" &&
                                    typeof r?.name === "string",
                            ))) &&
                    (p.quick === undefined ||
                        (Array.isArray(p.quick) &&
                            new Set(p.quick).size === p.quick.length &&
                            p.quick.every((value) =>
                                shortcuts.includes(value),
                            ))) &&
                    (p.output === undefined ||
                        (typeof p.output?.id === "string" &&
                            typeof p.output?.name === "string" &&
                            Number.isInteger(p.output.volume) &&
                            p.output.volume >= 0 &&
                            p.output.volume <= 100)) &&
                    typeof p.name === "string" &&
                    ["Left", "Right"].includes(p.side) &&
                    [100, 115, 130, 150].includes(p.scale) &&
                    /^#[a-f0-9]{6}$/i.test(p.accent),
            )
        )
            return data as ReturnType<typeof defaults>;
    } catch {}
    return defaults();
}
