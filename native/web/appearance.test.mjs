import assert from "node:assert/strict";

export async function verifyAppearance(browser, url) {
    const p = await browser.newPage({ viewport: { width: 558, height: 964 }, reducedMotion: "no-preference" });
    const errors = [];
    p.on("pageerror", e => errors.push(e.message));
    p.setDefaultTimeout(3500);
    const pad = key => p.evaluate(k => { window.nativeKey(k); window.nativeKey(""); }, key);
    const button = name => p.getByRole("button", { name, exact: typeof name === "string" });
    const click = name => button(name).click();
    const style = (selector, prop) => p.locator(selector).first().evaluate((el, key) => getComputedStyle(el).getPropertyValue(key), prop);
    const stored = key => p.evaluate(k => JSON.parse(localStorage.getItem(k)), key);
    await p.addInitScript(() => {
        const write = Storage.prototype.setItem;
        Storage.prototype.setItem = function(key, value) {
            if (key === window.refuseWrite) throw new DOMException("Storage full", "QuotaExceededError");
            write.call(this, key, value);
        };
    });
    try {
        await p.goto(url);
        await click("System");
        await click("Appearance");
        assert.equal(await button("Dark").getAttribute("aria-pressed"), "true");
        await click("Ice");
        await button("Dark").focus();
        await pad("ArrowRight");
        assert.equal(await p.locator(":focus").innerText(), "Light");
        await pad("Enter");
        assert.equal(await button("Light").getAttribute("aria-pressed"), "true");
        assert.equal(await style("article", "--accent"), "#0c5a98");
        assert.equal(await p.evaluate(() => document.querySelector(".actions").getBoundingClientRect().bottom
            <= document.querySelector("main").getBoundingClientRect().bottom), true);
        await click("Mint");
        await click("Increase radius");
        await click("Dark");
        assert.equal(await style("article", "--accent"), "#82cffc");
        await click("Light");
        assert.equal(await style("article", "--accent"), "#116851");
        assert.equal(await style("article", "--round"), "0.63em");
        await click("Cancel");
        assert.equal(await stored("themes.v1"), null);
        assert.equal(await p.locator("article.light").count(), 0);
        await click("Appearance");
        await click("Light");
        for (const key of ["themes.v1", "profiles.v1"]) {
            await p.evaluate(k => window.refuseWrite = k, key);
            await click("Apply");
            await p.getByText("Could not save theme changes").waitFor();
            assert.equal(await stored("themes.v1"), null);
            assert.equal(await button("Light").getAttribute("aria-pressed"), "true");
        }
        await p.evaluate(() => window.refuseWrite = "");
        await click("Apply");
        const [theme] = await stored("themes.v1");
        assert.equal(theme.version, 1);
        assert.equal(theme.colors.panel, "#fffaf3");
        await p.reload();
        await p.locator("article.light").waitFor();
        assert.equal(await style("article", "color-scheme"), "light");
        assert.equal(await style(".hero", "color"), "rgb(255, 250, 245)");
        assert.equal(await style(".playniteGlyph", "background-color"), "rgb(50, 46, 41)");
        await p.locator(".profile").click();
        assert.equal(await style(".menu", "background-color"), "rgb(255, 250, 243)");
        assert.equal(await style(".menu button", "color"), "rgb(33, 30, 27)");
        await click("Desktop");
        assert.equal(await p.locator("article.light").count(), 0);
        await p.locator(".profile").click();
        await click("Living room");
        await p.locator("article.light").waitFor();
        await click("System");
        assert.equal(await style("h3", "color"), "rgb(83, 78, 72)");
        assert.equal(await style(".tile", "color"), "rgb(255, 250, 245)");
        await click("Preferences");
        const motion = button(/^Reduce motion/);
        assert.equal(await motion.getAttribute("aria-pressed"), "false");
        await p.evaluate(() => window.refuseWrite = "reduceMotion");
        await motion.click();
        await p.getByText("Could not save motion preference").waitFor();
        assert.equal(await motion.getAttribute("aria-pressed"), "false");
        await p.evaluate(() => window.refuseWrite = "");
        await motion.focus();
        await pad("Enter");
        assert.equal(await stored("reduceMotion"), true);
        await p.reload();
        await p.locator("article.reduceMotion").waitFor();
        assert.equal(await style("article", "animation-name"), "none");
        await click("System");
        await click("Preferences");
        assert.equal(await motion.getAttribute("aria-pressed"), "true");
        assert.equal(await style(".detail", "animation-name"), "none");
        await p.emulateMedia({ reducedMotion: "reduce" });
        await motion.click();
        assert.equal(await stored("reduceMotion"), false);
        assert.equal(await style("article", "animation-name"), "none");
        await p.emulateMedia({ reducedMotion: "no-preference" });
        assert.equal(await style("article", "animation-name"), "panel-open");
        await p.emulateMedia({ forcedColors: "active" });
        await pad("ArrowDown");
        assert.equal(await style(":focus", "outline-style"), "solid");
        assert.notEqual(await style("article", "background-color"), await style("article", "color"));
        assert.deepEqual(errors, []);
    } finally {
        await p.close();
    }
}
