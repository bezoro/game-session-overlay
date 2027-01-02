import assert from "node:assert/strict";

// Stall native reads while paging through two hidden grids. Only a bounded
// number of IPC calls can be in flight, even when the disk cannot keep up.
export async function verifyGallery(browser, url) {
    const page = await browser.newPage({ viewport: { width: 558, height: 964 }, reducedMotion: "reduce" });
    const errors = [];
    page.setDefaultTimeout(5000);
    page.on("pageerror", e => errors.push(e.message));
    await page.addInitScript(() => {
        window.isTauri = true;
        window.requests = [];
        window.listings = [];
        window.waiting = [];
        // Encode once before navigation. A pending canvas.toBlob callback
        // would measure Chrome's idle encoder instead of a gallery read.
        function sample(width, height) {
            const canvas = document.createElement("canvas");
            canvas.width = width;
            canvas.height = height;
            const ctx = canvas.getContext("2d");
            ctx.fillStyle = "#6943b0";
            ctx.fillRect(0, 0, width, height);
            const binary = atob(canvas.toDataURL("image/png").split(",")[1]);
            return Uint8Array.from(binary, byte => byte.charCodeAt(0)).buffer;
        }
        const thumbnail = sample(320, 180);
        const full = sample(3840, 2160);
        window.__TAURI_INTERNALS__ = {
            transformCallback: () => 1,
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow(19);
                if (cmd === "session")
                    return { generation: 19, demo: false, windows: [], foreground: null, controller: null };
                if (cmd === "mixer") return { channels: [], microphone: null };
                if (cmd === "gallery") {
                    window.listings.push(args.offset);
                    if (args.offset && !window.freeList)
                        await new Promise(resolve => window.resumeList = resolve);
                    return { album: null, total: 108, status: null, photos: Array.from({ length: 12 }, (_, i) =>
                        ({ id: String(1797188400000 - args.offset - i), stamp: args.offset + i === 28 ? null : String(args.offset + i), folder: "Desktop" })) };
                }
                if (cmd === "viewer_bounds") window.expanded = args.expanded;
                if (cmd === "preview") {
                    const small = args.size === "thumbnail";
                    const key = (small ? "grid" : "full") + args.item.stamp;
                    window.requests.push(key);
                    if (args.token !== 19) throw Error("Stale token");
                    if (!window.free) await new Promise(resolve => window.waiting.push(resolve));
                    if (key === "full26") return new ArrayBuffer(8);
                    return (small ? thumbnail : full).slice(0);
                }
            }
        };
    });
    try {
        await page.goto(url);
        await page.getByRole("button", { name: "Screenshot", exact: true }).click();
        const photo = n => page.getByLabel("Open screenshot " + n, { exact: true });
        const label = n => page.locator(".viewer .caption span").getByText(n + " / 108", { exact: true }).waitFor();
        const image = page.locator('.viewer canvas[width="3840"][height="2160"]');
        await photo(1).click();
        await label(1);
        for (let n = 2; n <= 26; n++) await page.keyboard.press("PageDown");
        await page.waitForFunction(() => !!window.resumeList);
        await page.evaluate(() => {
            window.freeList = true;
            window.resumeList();
        });
        await label(26);
        assert.deepEqual(await page.evaluate(() => window.listings), [0, 12, 24]);
        assert.deepEqual(await page.evaluate(() => window.requests), ["grid0", "grid1", "full0"]);
        await page.evaluate(() => {
            window.free = true;
            window.waiting.splice(0).forEach(resolve => resolve());
        });
        await image.waitFor();
        assert.deepEqual(await page.evaluate(() => window.requests.slice(3)), ["full25"]);
        await page.keyboard.press("Escape");
        await page.waitForFunction(() => document.querySelectorAll('.photos canvas[width="320"]').length === 11);
        assert.equal(await page.evaluate(() => window.requests.length), 15);
        assert.equal(await page.locator(":focus").getAttribute("aria-label"), "Open screenshot 26");
        await photo(29).click();
        await label(29);
        await page.getByText("Preview unavailable", { exact: true }).waitFor();
        assert.ok(await page.getByLabel("Move to Recycle Bin").isDisabled());
        await page.keyboard.press("Escape");
        await page.waitForFunction(() => window.expanded === false);
        await photo(27).click();
        await page.getByText("Preview unavailable", { exact: true }).waitFor();
        await page.keyboard.press("PageUp");
        await label(26);
        await image.waitFor();
        assert.deepEqual(await image.evaluate(canvas => {
            const pixel = document.createElement("canvas").getContext("2d");
            pixel.drawImage(canvas, -2222, -999);
            return [...pixel.getImageData(0, 0, 1, 1).data];
        }), [105, 67, 176, 255]);
        await page.keyboard.press("Escape");
        await page.waitForFunction(() => window.expanded === false);
        // A detached page must release its backing surfaces even if something
        // outside the component still holds the old DOM nodes.
        await page.evaluate(() => {
            window.previous = [...document.querySelectorAll('.photos canvas[width="320"]')];
        });
        await photo(36).focus();
        await page.getByRole("button", { name: "Older" }).click();
        await photo(37).waitFor();
        assert.equal(await page.evaluate(() => window.previous.length), 11);
        assert.ok(await page.evaluate(() => window.previous.every(canvas =>
            !canvas.isConnected && !canvas.width && !canvas.height)));
        assert.deepEqual(errors, []);
    } finally {
        await page.close();
    }
}
