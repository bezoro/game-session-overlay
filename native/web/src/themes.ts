export const palette = {
    accent: "#ffc038",
    panel: "#292326",
    base: "#121113",
    text: "#fffaf5",
    secondary: "#dfd7d1",
    icons: "#fffaf5",
    divider: "#ffffff36",
    border: "#ffffff66",
    selection: "#ffbb2910",
    focus: "#ffc038",
    hover: "#ffffff13",
    disabled: "#99979a",
    track: "#ffffff38",
    fill: "#ffc038",
    indicator: "#ffc038",
    notification: "#292326",
    success: "#75e5b6",
    warning: "#ffc038",
    error: "#ff8b80",
};
const daylight: typeof palette = {
    accent: "#945000",
    panel: "#fffaf3",
    base: "#f0eee9",
    text: "#211e1b",
    secondary: "#534e48",
    icons: "#322e29",
    divider: "#49392635",
    border: "#46341e59",
    selection: "#a754001a",
    focus: "#945000",
    hover: "#5a381514",
    disabled: "#716b64",
    track: "#66574647",
    fill: "#945000",
    indicator: "#945000",
    notification: "#fffdf8",
    success: "#0d654c",
    warning: "#864000",
    error: "#ac252c",
};
const darkAccents = [palette.accent, "#82cffc", "#75e5b6"];
const lightAccents = [daylight.accent, "#0c5a98", "#116851"];
export function accents(light: boolean) {
    return light ? lightAccents : darkAccents;
}
export function colorPreset(light: boolean, previousAccent: string) {
    const previous = previousAccent.toLowerCase();
    const index = Math.max(
        darkAccents.indexOf(previous),
        lightAccents.indexOf(previous),
    );
    const accent = accents(light)[Math.max(0, index)];
    return {
        ...(light ? daylight : palette),
        accent,
        focus: accent,
        fill: accent,
        indicator: accent,
    };
}
export type Color = keyof typeof palette;
export const channels = Object.keys(palette) as Color[];
export const sections = ["Tools", "Audio", "Shortcuts", "Media"] as const;
export type Section = (typeof sections)[number];
export type Theme = {
    version: 1;
    name: string;
    colors: typeof palette;
    radius: number;
    opacity: number;
    blur: number;
    density: "Compact" | "Standard" | "Spacious";
    layout: Section[];
};
export function defaults(accent: string): Theme {
    return {
        version: 1,
        name: "Custom",
        colors: {
            ...palette,
            accent,
            focus: accent,
            fill: accent,
            indicator: accent,
        },
        radius: 58,
        opacity: 95,
        blur: 0,
        density: "Standard",
        layout: [...sections],
    };
}
export const hex = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i;
export function valid(t: Theme): boolean {
    return (
        t?.version === 1 &&
        typeof t.name === "string" &&
        t.name.trim().length > 0 &&
        t.name.length <= 40 &&
        !/[\u0000-\u001f]/.test(t.name) &&
        channels.every(
            (k) => typeof t.colors?.[k] === "string" && hex.test(t.colors[k]),
        ) &&
        [t.opacity, t.radius, t.blur].every(
            (n) => Number.isInteger(n) && n >= 0 && n <= 100,
        ) &&
        ["Compact", "Standard", "Spacious"].includes(t.density) &&
        Array.isArray(t.layout) &&
        t.layout.length === sections.length &&
        sections.every((k) => t.layout.includes(k))
    );
}
export function library(): Theme[] {
    try {
        const data = JSON.parse(localStorage.getItem("themes.v1") ?? "[]");
        if (Array.isArray(data)) return data.filter(valid);
    } catch {}
    return [];
}
export function copy(t: Theme): Theme {
    return { ...t, colors: { ...t.colors }, layout: [...t.layout] };
}
export function css(t: Theme) {
    const colors = channels.map((k) => "--" + k + ":" + t.colors[k]);
    const density = { Compact: 0.8, Standard: 1, Spacious: 1.25 }[t.density];
    return [
        ...colors,
        "--round:" + t.radius / 100 + "em",
        "--opacity:" + t.opacity + "%",
        "--blur:" + t.blur / 5 + "px",
        "--spacing:" + density,
    ].join(";");
}

export function hsv(hex: string) {
    const [r, g, b] = [1, 3, 5].map(
        (i) => parseInt(hex.slice(i, i + 2), 16) / 255,
    );
    const top = Math.max(r, g, b),
        delta = top - Math.min(r, g, b);
    const angle = !delta
        ? 0
        : top === r
          ? (g - b) / delta
          : top === g
            ? 2 + (b - r) / delta
            : 4 + (r - g) / delta;
    return {
        h: (Math.round(60 * angle) + 360) % 360,
        s: top ? Math.round((100 * delta) / top) : 0,
        v: Math.round(top * 100),
        a:
            hex.length === 9
                ? Math.round((parseInt(hex.slice(7), 16) * 100) / 255)
                : 100,
    };
}
export function rgb({ h, s, v, a }: ReturnType<typeof hsv>) {
    const byte = (n: number) =>
        Math.round(n * 255)
            .toString(16)
            .padStart(2, "0");
    const component = (n: number) => {
        const k = (n + h / 60) % 6;
        return byte(
            (v / 100) * (1 - (s / 100) * Math.max(0, Math.min(k, 4 - k, 1))),
        );
    };
    return (
        "#" +
        component(5) +
        component(3) +
        component(1) +
        (a < 100 ? byte(a / 100) : "")
    );
}
function luminance(hex: string) {
    return [1, 3, 5].reduce((sum, i, n) => {
        const x = parseInt(hex.slice(i, i + 2), 16) / 255;
        return (
            sum +
            [0.2126, 0.7152, 0.0722][n] *
                (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)
        );
    }, 0);
}

// Derive the scheme from the surfaces, including for previously saved or
// imported palettes. No extra mode bit can drift out of sync with the colors.
export function lightSurfaces(colors: Theme["colors"]) {
    return (luminance(colors.panel) + luminance(colors.base)) / 2 > 0.18;
}

export function contrast(t: Theme) {
    return Math.min(
        ...[t.colors.panel, t.colors.base].map((bg) => {
            const ratio =
                (luminance(t.colors.text) + 0.05) / (luminance(bg) + 0.05);
            return Math.max(ratio, 1 / ratio);
        }),
    );
}
