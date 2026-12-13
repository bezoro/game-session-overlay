import { chromium } from "playwright-core";
import { preview } from "vite";
import assert from "node:assert/strict";
const server = await preview({ preview: { host: "127.0.0.1", port: 0 } });
const browser = await chromium.launch({ channel: "chrome" });
try {
    const p = await browser.newPage({
        viewport: { width: 558, height: 964 },
        reducedMotion: "reduce",
    });
    p.setDefaultTimeout(2600);
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    await p.goto(server.resolvedUrls.local[0]);
    const key = (k) => p.keyboard.press(k);
    const click = (name) =>
        p.getByRole("button", { name, exact: true }).first().click();
    await p.locator(".hero").waitFor();
    for (const height of [684, 964, 1026, 1368, 2052]) {
        await p.setViewportSize({
            width: Math.round((height * 55) / 95),
            height,
        });
        for (const tab of ["Session", "Apps", "System"]) {
            await click(tab);
            const overflow = await p
                .locator("main")
                .evaluate((m) => [
                    m.scrollWidth - m.clientWidth,
                    m.scrollHeight - m.clientHeight,
                ]);
            assert.equal(overflow[0], 0);
            if (tab !== "System")
                assert(overflow[1] < 2, tab + " overflow " + overflow);
            if (height === 964 && process.env.GSO_SCREENSHOTS) {
                await p.mouse.move(0, 0);
                await p.screenshot({
                    path: process.env.GSO_SCREENSHOTS + "/" + tab + ".png",
                });
            }
        }
    }
    await click("Session");
    await click("Mute Game volume");
    assert.equal(
        await p.getByRole("slider").getAttribute("aria-valuetext"),
        "70%, muted",
    );
    await key("PageDown");
    await key("ArrowDown");
    await key("ArrowRight");
    await key("y");
    assert.equal(
        await p.locator("input").nth(1).getAttribute("aria-valuetext"),
        "41%, muted",
    );
    await key("x");
    await click("Close window…");
    assert.equal(
        await p.evaluate(() => document.activeElement.textContent.trim()),
        "Cancel",
    );
    await key("Escape");
    await key("Escape");
    await click("System");
    await click("Delete Desktop");
    await click("Cancel");
    assert.equal(await p.locator(".tile").count(), 2);
    await click("Preferences");
    await key("Escape");
    assert.equal(
        await p.evaluate(() => document.activeElement.textContent.trim()),
        "Preferences",
    );
    assert.deepEqual(errors, []);
    console.log(
        "Three tabs, five sizes, audio, navigation and confirmation checks passed.",
    );
} finally {
    await browser.close();
    await server.close();
}
