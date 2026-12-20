import { tick } from "svelte";
export function items(root: HTMLElement) {
    return [
        ...root.querySelectorAll<HTMLElement>("button:not(:disabled),input"),
    ].filter((el) => el.offsetWidth > 0 && !el.closest("[inert]"));
}
export async function focusFirst(selector = "main") {
    await tick();
    const region = document.querySelector<HTMLElement>(selector);
    if (region) items(region)[0]?.focus({ preventScroll: true });
}
export function move(root: HTMLElement, key: string) {
    const current = document.activeElement as HTMLElement;
    const list = items(root);
    if (!list.includes(current)) {
        list[0]?.focus();
        return;
    }
    const dx = key === "ArrowRight" ? 1 : key === "ArrowLeft" ? -1 : 0;
    const dy = key === "ArrowDown" ? 1 : key === "ArrowUp" ? -1 : 0;
    const center = (e: HTMLElement) => {
        const r = e.getBoundingClientRect();
        return [r.x + r.width / 2, r.y + r.height / 2];
    };
    const [x, y] = center(current);
    let next: HTMLElement | undefined,
        best = Infinity;
    const volume = current.closest(".volume");
    for (const item of list) {
        if (volume?.contains(item)) continue;
        const [u, v] = center(item);
        if (dx ? dx * (u - x) <= 1 || Math.abs(y - v) > 8 : dy * (v - y) <= 1)
            continue;
        const score = dx
            ? Math.abs(u - x)
            : Math.abs(v - y) + 0.4 * Math.abs(u - x);
        if (score < best) {
            best = score;
            next = item;
        }
    }
    next?.focus();
}
