import assert from "node:assert/strict";

export async function verifyDisplays(browser, url) {
    const p = await browser.newPage({ viewport: { width: 558, height: 964 }, reducedMotion: "reduce" });
    try {
        p.setDefaultTimeout(4000);
        const errors = [];
        p.on("pageerror", error => errors.push(error.message));
        await p.clock.install();
        await p.addInitScript(() => {
            const priority = [
                { id: "tv", name: "Generic PnP Monitor · 1920×1080" },
                { id: "steam", name: "Steam" },
            ];
            localStorage.setItem("profiles.v1", JSON.stringify({
                active: "Living room",
                profiles: [{ name: "Living room", scale: 100, side: "Left", accent: "#ffc038", priority, placement: "priority" }],
            }));
            window.tv = { id: "tv", host: true, name: "Room · TV", resolution: "3840×2160", hz: 120, hdr: "On", writable: true, route: "tv-path" };
            window.desk = { id: "desk", host: false, name: "Studio", resolution: null, hz: 60, hdr: "Unsupported", writable: false, route: null };
            window.requests = [];
            window.isTauri = true;
            window.__TAURI_INTERNALS__ = {
                async invoke(cmd) {
                    if (cmd === "ready") return window.nativeShow(19);
                    if (cmd === "session") return { generation: 19, demo: false, windows: [], foreground: null, controller: null };
                    if (cmd === "mixer") return { channels: [], microphone: null };
                    if (cmd === "displays") return new Promise((resolve, reject) => window.requests.push({ resolve, reject }));
                    if (cmd === "display_details") return [window.tv, window.desk];
                    if (cmd === "preview_hdr") window.unexpectedTrial = true;
                },
            };
        });
        await p.goto(url);
        const button = name => p.getByRole("button", { name, exact: true }).first();
        const back = () => p.keyboard.press("Escape");
        const saved = () => p.evaluate(() => JSON.parse(localStorage.getItem("profiles.v1")).profiles[0].priority);
        const rows = p.locator(".priorityRow span");
        const read = async index => {
            await p.clock.fastForward(3050);
            await p.waitForFunction(n => window.requests.length === n, index);
        };
        await p.locator(".hero").waitFor();
        await button("System").click();
        await button(/^Guide display/).click();
        await button("Priority list").click();
        await p.getByText("Checking displays…").waitFor();
        assert.doesNotMatch(await rows.first().innerText(), /offline/);
        await back();
        await button("Priority list").click();
        await p.waitForFunction(() => window.requests.length === 2);
        await p.evaluate(() => window.requests[1].resolve([window.tv, window.desk]));
        const down = button("Move Room · TV · 3840×2160 down");
        await down.waitFor();
        await p.evaluate(() => window.requests[0].resolve([window.desk]));
        assert.deepEqual(await rows.allInnerTexts(), ["Room · TV · 3840×2160", "Steam"]);
        assert.equal((await saved())[0].name, "Generic PnP Monitor · 1920×1080");
        await down.click();
        const order = await saved();
        assert.deepEqual(order, [{ id: "steam", name: "Steam" }, { id: "tv", name: "Room · TV · 3840×2160" }]);

        await read(3);
        await p.evaluate(() => window.requests[2].resolve([window.desk]));
        await p.getByText("Room · TV · 3840×2160 (offline)").waitFor();
        await read(4);
        await p.evaluate(() => window.requests[3].reject("temporarily unavailable"));
        await p.getByText("Display list unavailable. Retrying…").waitFor();
        assert.doesNotMatch(await rows.last().innerText(), /offline/);
        await read(5);
        await p.evaluate(() => window.requests[4].resolve([{ ...window.tv, resolution: "2560×1440" }]));
        await button("Move Room · TV · 2560×1440 up").waitFor();
        assert.deepEqual(await saved(), order);
        await back();
        await back();
        await button(/^Display details/).click();
        await p.getByText("3840×2160", { exact: true }).waitFor();
        await button("Turn HDR off").click();
        await p.getByText("Turn HDR off for Room · TV?", { exact: true }).waitFor();
        await button("Cancel").click();
        await button("Studio").click();
        await p.locator(".row").filter({ hasText: "Resolution" }).getByText("Unknown").waitFor();
        await p.clock.fastForward(3050);
        assert.deepEqual(await p.evaluate(() => [window.requests.length, !!window.unexpectedTrial]), [5, false]);
        assert.deepEqual(errors, []);
    } finally {
        await p.close();
    }
}
