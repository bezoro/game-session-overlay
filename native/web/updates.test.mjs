import assert from "node:assert/strict";

// Drive the production UI with an isolated provider. No package is downloaded
// and the mocked installer always refuses the final request.
export async function verifyUpdates(browser, url) {
    const page = await browser.newPage({ viewport: { width: 558, height: 964 }, reducedMotion: "reduce" });
    page.setDefaultTimeout(3000);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.addInitScript(() => {
        let next = 0;
        window.isTauri = true;
        window.calls = [];
        window.copies = [];
        Object.defineProperty(navigator, "clipboard", {value: {
            async writeText(text) {
                if (window.blockCopy) throw new Error("Clipboard unavailable");
                window.copies.push(text);
            },
        }});
        window.__TAURI_INTERNALS__ = {
            transformCallback: () => ++next,
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow(19);
                if (cmd === "session") return {
                    generation: 19, demo: false, elevated: false, windows: [],
                    foreground: null, controller: { Slot: 0, Level: "Full", Source: "XInputWireless" },
                };
                if (cmd === "mixer") return {channels: [], microphone: null};
                if (cmd === "build_version") return "0.58.0-preview.150.1+91eb968";
                if (cmd === "recent_diagnostics") {
                    window.calls.push(cmd);
                    if (args.token !== 19) throw "Stale opening";
                    if (window.holdCopy) return new Promise(resolve => window.finishCopy = resolve);
                    return ["2026-12-30T19:45:00.065Z opening=19 source=guide"];
                }
                if (cmd === "update_status") return {
                    installed: !window.portable, channel: "testing",
                    canInstall: !window.portable && !window.elevated,
                };
                if (cmd === "update_catalog") {
                    window.calls.push(cmd);
                    if (args.channel === "stable") return new Promise(resolve => window.finishStable = resolve);
                    if (window.offline) throw "Could not reach GitHub Releases.";
                    return ["newer","current","earlier"].map((relation, i) => ({
                        channel: args.channel, version: "0.58.0-preview." + (151-i) + ".1+91eb968",
                        relation, digest: String(i).repeat(64), size: 10769000,
                        notes: ("Release changes and fixes.\n").repeat(35)+"Last line <b>untrusted</b>",
                    }));
                }
                if (cmd === "download_update") {
                    window.calls.push(cmd);
                    window.selection = args.selection;
                    args.progress.onmessage(52);
                    return new Promise(resolve => window.finishDownload = resolve);
                }
                if (cmd === "cancel_update") window.calls.push(cmd);
                if (cmd === "install_update") {
                    window.calls.push(cmd);
                    throw "The Windows updater did not start.";
                }
            }
        };
    });
    const click = name => page.getByRole("button", {name, exact: true}).first().click();
    const calls = name => page.evaluate(key => window.calls.filter(c => c === key).length, name);
    const release = i => page.locator('[data-release="' + i + '"]');
    const pad = key => page.evaluate(k => {window.nativeKey(k);window.nativeKey("");},key);
    const check = () => click("Check for updates");
    const noOverflow = async () => assert.ok(await page.locator("main").evaluate(m => m.scrollWidth <= m.clientWidth+1));
    try {
        await page.goto(url);
        await page.locator(".hero").waitFor();
        await click("System");
        await click("About");
        await page.getByRole("button", {name:"Testing",pressed:true}).waitFor();
        assert.equal(await calls("update_catalog"),0);
        await click("Copy build info");
        assert.equal(await calls("recent_diagnostics"), 0);
        const build = "Game Session Overlay\nv0.58.0-preview.150.1+91eb968";
        assert.deepEqual(await page.evaluate(() => window.copies), [build]);
        await pad("ArrowDown");
        await page.getByRole("button", {name: "Copy diagnostics"}).and(page.locator(":focus")).waitFor();
        await pad("Enter");
        await page.getByText("Diagnostics copied", {exact:true}).waitFor();
        assert.deepEqual(await page.evaluate(() => window.copies), [
            build, build + "\nRecent overlay events (UTC)\n2026-12-30T19:45:00.065Z opening=19 source=guide",
        ]);
        await page.evaluate(() => window.blockCopy = true);
        await click("Copy diagnostics");
        await page.getByText("Could not copy diagnostics", {exact:true}).waitFor();
        await page.evaluate(() => { window.blockCopy = false; window.holdCopy = true; });
        await click("Copy diagnostics");
        await page.waitForFunction(() => !!window.finishCopy);
        await pad("Escape");
        await click("About");
        await page.evaluate(() => window.finishCopy(["stale"]));
        await page.getByRole("button", {name:"Testing",pressed:true}).waitFor();
        assert.equal(await page.evaluate(() => window.copies.length), 2);
        await click("Stable");
        await check();
        await page.waitForFunction(() => !!window.finishStable);
        await click("Testing");
        await check();
        await release(0).waitFor();
        await page.evaluate(() => window.finishStable([]));
        assert.equal(await page.locator("[data-release]").count(),3);
        for(const height of [684,964,2052]){
            await page.setViewportSize({width:Math.round(height*55/95),height});
            await noOverflow();
        }
        await page.setViewportSize({width:558,height:964});
        await release(0).click();
        await page.locator(".crumb").getByText("About").waitFor();
        await page.locator("[data-action]:focus").waitFor();
        await noOverflow();
        assert.equal(await page.locator(".notes b").count(),0);
        await pad("ArrowDown");
        await page.locator("[data-list]:focus").waitFor();
        for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowDown");
        assert.ok(await page.locator("main").evaluate(m=>m.scrollHeight-m.scrollTop-m.clientHeight<2));
        await page.locator("[data-list]:focus").waitFor();
        for (let i = 0; i < 7 && await page.locator("[data-list]:focus").count(); i++)
            await page.keyboard.press("ArrowUp");
        await page.locator("[data-action]:focus").waitFor();
        await pad("Enter");
        await page.getByText("52%").waitFor();
        assert.deepEqual(await page.evaluate(()=>window.selection),{
            channel:"testing",version:"0.58.0-preview.151.1+91eb968",digest:"0".repeat(64),
        });
        await pad("Escape");
        await page.getByText("Download update", {exact:true}).waitFor();
        assert.ok(await calls("cancel_update")>=1);
        await page.evaluate(() => window.finishDownload());
        assert.equal(await page.getByText("Package verified").count(),0);
        await page.keyboard.press("Escape");
        await release(0).waitFor();
        await release(1).click();
        await page.getByText("This version is installed.").waitFor();
        assert.equal(await page.locator("[data-action]").count(),0);
        await click("All releases");
        await release(2).click();
        await click("Download earlier version");
        await page.getByText("52%").waitFor();
        await page.evaluate(() => window.finishDownload());
        await click("Restore this version");
        await page.getByText("This replaces your current build", {exact:false}).waitFor();
        await page.keyboard.press("Escape");
        assert.equal(await calls("install_update"),0);
        await click("Restore this version");
        await click("Restart overlay");
        await page.getByRole("alert").waitFor();
        assert.equal(await calls("install_update"),1);
        await click("All releases");
        await page.evaluate(()=>window.offline=true);
        await check();
        await page.getByText("Could not reach GitHub Releases.").waitFor();
        assert.equal(await page.locator("[data-release]").count(),0);
        for (const mode of ["portable","elevated"]) {
            await page.keyboard.press("Escape");
            await page.evaluate(key => {
                window.offline = false;
                window.portable = key === "portable";
                window.elevated = key === "elevated";
            },mode);
            await click("About");
            await check();
            await release(0).click();
            await page.getByText(mode==="portable" ? "Install the native app to apply updates." : "Switch to standard mode to update.").waitFor();
            assert.equal(await page.locator("[data-action]").count(),0);
            await click("All releases");
        }
        assert.deepEqual(errors,[]);
        console.log("Update channels, stale checks, notes, cancellation, rollback consent and recovery passed.");
    }finally{
        await page.close();
    }
}
