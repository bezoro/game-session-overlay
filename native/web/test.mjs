import { chromium } from "playwright-core";
import { verifyUpdates } from "./updates.test.mjs";
import { verifyGallery } from "./gallery.test.mjs";
import { verifyPlaynite } from "./playnite.test.mjs";
import { verifyAppearance } from "./appearance.test.mjs";
import { verifyDisplays } from "./displays.test.mjs";
import { verifyProfiles } from "./profiles.test.mjs";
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
            if (tab === "Session") {
                const radius = await p.locator(".pair.separated button").first()
                    .evaluate(el => getComputedStyle(el).borderRadius);
                const audioRadii = await p.locator(".strip > button:not(:first-child)")
                    .evaluateAll(buttons => buttons.map(el => getComputedStyle(el).borderRadius));
                assert.deepEqual(audioRadii, [radius, radius]);
                const [above, below] = await p.locator(".hints").evaluate((row) => {
                    const button = row.lastElementChild.getBoundingClientRect();
                    return [
                        button.top - row.previousElementSibling.getBoundingClientRect().bottom,
                        row.nextElementSibling.getBoundingClientRect().top - button.bottom,
                    ];
                });
                assert(above > 0 && Math.abs(above - below) < 1, `Shortcut gaps at ${height}px: ${above}, ${below}`);
            }
            if (height === 964 && process.env.GSO_SCREENSHOTS) {
                await p.mouse.move(0, 0);
                await p.screenshot({
                    path: process.env.GSO_SCREENSHOTS + "/" + tab + ".png",
                });
            }
        }
    }
    await click("Session");
    await click("Keyboard");
    await click("Shift");
    await click("Q");
    await click("Shift");
    await click("#+=");
    await click("ç");
    assert.equal(await p.locator("output").textContent(), "Qç");
    await click("Backspace");
    assert.equal(await p.locator("output").textContent(), "Q");
    await click("Type text");
    await p.keyboard.press("Escape");
    await click("Keyboard");
    assert.equal(await p.locator("output").textContent(), "Compose text");
    await p.keyboard.press("Escape");
    await click("Screenshot");
    await p.getByAltText("Screenshot preview").waitFor();
    await click("Older");
    assert.match(await p.locator(".caption").textContent(), /2 \/ 2/);
    await click("Newer");
    assert.match(await p.locator(".caption").textContent(), /1 \/ 2/);
    await click("All screenshots");
    await click("Open screenshot 1");
    await p.getByAltText("Full screenshot").waitFor();
    await key("PageDown");
    assert.match(await p.locator(".caption").textContent(), /2 \/ 2/);
    await key("PageUp");
    await key("Escape");
    assert.equal(await p.locator(":focus").getAttribute("aria-label"),"Open screenshot 1");
    await click("Move to Recycle Bin");
    await click("Cancel");
    assert.equal(await p.locator(".photos button").count(),2);
    await click("Move to Recycle Bin");
    await click("Confirm");
    await p.waitForFunction(()=>document.querySelectorAll(".photos button").length===1);
    await p.keyboard.press("Escape");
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

    const app = p.locator(".card").nth(1);
    await app.locator(".switch").focus();
    await key("Tab");
    await key("Enter");
    await p.getByRole("button", { name: "Close window…" }).waitFor();
    await key("Escape");
    await app.locator(".speaker").focus();
    await key("Enter");
    assert.equal(
        await app.locator("input").getAttribute("aria-valuetext"),
        "41%",
    );
    await key("x");
    await p.getByText("Move cursor to corner").waitFor();
    await click("Move to this display");
    assert.match(
        await p.locator("aside").textContent(),
        /Move to this display/,
    );
    await click("Close window…");
    assert.equal(
        await p.evaluate(() => document.activeElement.textContent.trim()),
        "Cancel",
    );
    await key("Escape");
    await key("Escape");
    await p.locator(".switch").last().focus();
    await key("ArrowDown");
    assert.match(await p.locator(":focus").textContent(), /Previous window/);
    await key("ArrowRight");
    assert.match(await p.locator(":focus").textContent(), /Recent/);
    await key("ArrowDown");
    assert.match(await p.locator(":focus").textContent(), /Advanced mixer/);
    await key("ArrowUp");
    await key("ArrowRight");
    await key("Enter");
    assert.match(
        await p.locator(".recentTitle").first().textContent(),
        /Discord/,
    );
    assert.equal(await p.locator(".recentTitle").count(), 2);
    await key("Escape");
    await click("System");
    await p.getByRole("button", { name: /Controller shortcuts/ }).click();
    await click("View + Menu");
    assert.equal(await p.evaluate(() => localStorage.getItem("controller.activation")), "chord");
    await p.getByRole("button", { name: /Swap X and Y/ }).click();
    await p.reload();
    await p.locator(".hero").waitFor();
    await p.evaluate(() => {window.nativeKey("ArrowDown"); window.nativeKey("");});
    assert.equal(await p.locator(".hints kbd").first().textContent().then(s => s.trim()), "Y");
    await p.evaluate(() => {window.nativeKey("y"); window.nativeKey("");});
    await p.getByText("Move cursor to corner").waitFor();
    await click("System");
    await p.getByRole("button", { name: /Controller shortcuts/ }).click();
    assert.equal(await p.getByRole("button", { name: "View + Menu" }).getAttribute("aria-pressed"), "true");
    await p.getByRole("button", { name: /Swap X and Y/ }).click();
    await click("Guide");
    await p.getByRole("button", {name:/Mouse Mode/}).click();
    await p.getByRole("button", {name:/^Speed/}).click();
    await p.getByRole("button", {name:/Invert scrolling/}).click();
    await click("Test controls");
    await key("Enter");
    await key("Enter");
    await p.getByText("Double click", {exact:true}).waitFor();
    await key("x");
    await p.getByText("Right click", {exact:true}).waitFor();
    await key("y");
    await p.getByRole("heading", {name:"Test keyboard"}).waitFor();
    await key("Escape");
    await p.locator(".board").waitFor();
    await key("Escape");
    await p.getByRole("button", {name:"Test controls"}).waitFor();
    await key("Escape");
    await p.getByRole("button", {name:/Mouse Mode/}).click();
    assert.equal(await p.getByRole("button", {name:/^Speed/}).locator("small").textContent(), "125%");
    assert.equal(await p.getByRole("button", {name:/Invert scrolling/}).getAttribute("aria-pressed"), "true");
    await key("Escape");
    await p.getByRole("button", { name: /Swap A and B/ }).click();
    await p.evaluate(() => {window.nativeKey("Enter"); window.nativeKey("");});
    await p.getByRole("button", { name: /Controller shortcuts/ }).click();
    await p.getByRole("button", { name: /Swap A and B/ }).click();
    await key("Escape");
    await p.getByRole("button", {name:/Display details/}).click();
    await p.getByText("120 Hz").waitFor();
    await click("Turn HDR off");
    await click("Cancel");
    await click("Turn HDR off");
    await click("Try change");
    assert.equal(await p.locator(":focus").innerText(), "Revert");
    await key("Enter");
    await p.getByText("Previous HDR setting restored.").waitFor();
    await click("Turn HDR off");
    await click("Try change");
    await key("ArrowRight");
    await key("Enter");
    await p.getByText("HDR setting kept.").waitFor();
    await p.getByRole("button", { name: "Turn HDR on" }).waitFor();
    await p.getByRole("button",{name:/Desktop/}).first().click();
    await p.getByText("59.94 Hz").waitFor();
    await p.getByText("Unsupported").waitFor();
    assert.equal(await p.getByRole("button", { name: /Turn HDR/ }).count(), 0);
    await key("Escape");
    await p.getByRole("button", { name: /Guide display/ }).click();
    await click("Follow game");
    assert.match(
        await p.getByRole("button", { name: /Guide display/ }).textContent(),
        /Follow game/,
    );
    await p.getByRole("button", { name: /Guide display/ }).click();
    await click("Priority list");
    await click("Use this order");
    await p.getByRole("button", { name: /Living room TV/ }).click();
    assert.match(
        await p.locator(".priorityRow").first().textContent(),
        /Living room TV/,
    );
    await p.getByLabel("Move Playnite up").click();
    assert.match(
        await p.locator(".priorityRow").first().textContent(),
        /Playnite/,
    );
    await p.getByLabel("Remove Steam").click();
    assert.equal(
        await p.locator(".priorityRow").filter({ hasText: "Steam" }).count(),
        0,
    );
    await key("Escape");
    await key("Escape");
    await click("Quick access");
    await click("Task View");
    await p.getByLabel("Move Task View up").click();
    await p.getByLabel("Hide Playnite").click();
    assert.match(
        await p.locator(".priorityRow").first().textContent(),
        /Task View/,
    );
    await click("Restore defaults");
    await key("Escape");
    await p.getByRole("button", { name: /Edit profile/ }).click();
    await p.getByLabel("Profile name").fill("Family TV");
    await click("Rename");
    await click("Save current output and volume");
    await click("Apply audio");
    await click("Cancel");
    await key("Escape");
    await click("Delete Desktop");
    await click("Cancel");
    assert.equal(await p.locator(".tile").count(), 2);
    await click("Preferences");
    await p.getByRole("button",{name:/^Navigation sounds/}).click();
    await p.getByRole("button",{name:/^Slider/}).click();
    await p.getByRole("button",{name:/^All sounds/}).click();
    assert.equal(await p.getByRole("button",{name:/^Preview /,disabled:true}).count(),4);
    await p.reload();
    await click("System");
    await click("Preferences");
    await p.getByRole("button",{name:/^Navigation sounds/}).click();
    assert.equal(await p.getByRole("button",{name:/^Preview /,disabled:true}).count(),4);
    await p.getByRole("button",{name:/^All sounds/}).click();
    assert.equal(await p.getByRole("button",{name:/^Preview /,disabled:true}).count(),1);
    assert(await p.getByRole("button",{name:"Preview Slider"}).isDisabled());
    await key("Escape");
    const outside = p.getByRole("button", {name:/Dismiss on outside click/});
    assert.equal(await outside.getAttribute("aria-pressed"),"true");
    await outside.click();
    await p.evaluate(() => window.nativeOutside(0));
    assert.equal(await outside.getAttribute("aria-pressed"),"false");
    await p.evaluate(() => window.nativeOutside(0,true));
    assert.equal(await p.locator("article.hidden").count(),1);
    await p.evaluate(() => window.nativeShow());
    await click("System");
    await click("Preferences");
    await outside.click();
    await p.evaluate(() => window.nativeOutside(123));
    assert.equal(await outside.getAttribute("aria-pressed"),"true");
    const startup = p.getByRole("button", {name:/Start with Windows/});
    assert.equal(await startup.getAttribute("aria-pressed"), "true");
    await startup.click();
    assert.equal(await startup.getAttribute("aria-pressed"), "false");
    await key("Escape");
    await click("Preferences");
    assert.equal(await startup.getAttribute("aria-pressed"), "false");
    await startup.click();
    await key("Escape");
    assert.equal(
        await p.evaluate(() => document.activeElement.textContent.trim()),
        "Preferences",
    );

    await click("Session");
    const slider = p.getByRole("slider");
    const { x, y, width, height } = await slider.boundingBox();
    const level = async () => Number(await slider.inputValue());
    await p.mouse.move(x + width * 0.7, y + height / 2);
    await p.mouse.down();
    await p.mouse.move(x + width * 0.3, y + height / 2, { steps: 8 });
    await p.mouse.up();
    const start = await level();
    assert(Math.abs(start - 30) < 3);
    await p.locator(".speaker").focus();
    const clock = new Date("2026-12-13T12:00:00Z");
    await p.clock.install({ time: clock });
    await p.clock.pauseAt(new Date(+clock + 1000));
    const pad = (direction) =>
        p.evaluate((k) => window.nativeKey(k), direction);
    const trigger = (value) =>
        p.evaluate((v) => window.nativePressure(v), value);
    await trigger(1);
    assert.equal(await level(), start + 1);
    assert.equal(await p.locator("footer .trigger").count(), 2);
    assert.equal(
        await slider.evaluate((el) => getComputedStyle(el).cursor),
        "none",
    );
    await p.clock.runFor(800);
    const slow = await level();
    await trigger(10);
    await p.clock.runFor(800);
    const fast = await level();
    assert(fast - slow > slow - start && slow > start + 1);
    await trigger(0);
    await p.clock.runFor(500);
    assert.equal(await level(), fast);
    await trigger(-5);
    await trigger(0);
    assert.equal(await level(), fast - 1);

    const tap = async (key) => {
        await pad(key);
        await pad("");
    };
    await tap("ArrowRight");
    assert.equal(
        await p.locator(":focus").getAttribute("aria-label"),
        "Microphone",
    );
    await tap("ArrowRight");
    assert.equal(
        await p.locator(":focus").getAttribute("aria-label"),
        "Audio output",
    );
    await tap("ArrowLeft");
    await tap("ArrowLeft");
    assert.equal(await p.locator(".volume :focus").count(), 1);
    assert.equal(await level(), fast - 1);
    await p.mouse.move(15, 15);
    assert.notEqual(
        await slider.evaluate((el) => getComputedStyle(el).cursor),
        "none",
    );
    await slider.focus();
    await key("ArrowRight");
    assert.equal(await level(), fast);
    const beforeMute = await slider.getAttribute("aria-valuetext");
    await pad("Enter");
    assert.equal(await slider.getAttribute("aria-valuetext"), beforeMute);
    await pad(null);
    await pad("");
    assert.equal(await slider.getAttribute("aria-valuetext"), beforeMute);
    await pad("Enter");
    await pad("");
    assert.notEqual(await slider.getAttribute("aria-valuetext"), beforeMute);
    assert.equal(await level(), fast);
    await pad("x");
    await pad("");
    await p.getByRole("slider", { name: "App volume" }).waitFor();
    assert(await p.locator(".speaker:focus").count());
    await trigger(-5);
    await trigger(0);
    assert.equal(await level(), fast - 1);
    await pad("ArrowDown");
    await pad("");
    assert.equal(await p.locator(".volume :focus").count(), 0);
    await pad("Escape");
    await pad("");
    await p.locator(".hero").waitFor();
    await pad("Escape");
    await p.clock.runFor(1800);
    assert.equal(await p.locator("article.hidden").count(), 0);
    await pad(null);
    await pad("");
    assert.equal(await p.locator("article.hidden").count(), 0);
    await pad("Escape");
    await pad("");
    assert.equal(await p.locator("article.hidden").count(), 1);
    await p.emulateMedia({ reducedMotion: "no-preference" });
    const animation = () => p.locator(".screen").evaluate(el => getComputedStyle(el).animationName);
    await p.evaluate(() => window.nativeShow(0, true));
    assert.equal(await animation(), "none");
    await key("PageDown");
    assert.equal(await animation(), "slide");
    await p.evaluate(() => window.nativeShow(0, true));
    assert.equal(await animation(), "none");
    // Session automation remains independent of tabs. A late profile claim
    // cannot overwrite a user's navigation, a new opening or blocked edits.
    const control = await browser.newPage({ reducedMotion: "reduce" });
    control.setDefaultTimeout(2700);
    control.on("pageerror", (e) => errors.push(e.message));
    await control.addInitScript(() => {
        window.isTauri = true;
        window.__TAURI_INTERNALS__ = {
            async invoke(command, args) {
                if (command === "ready") {
                    window.initialPanel = args.panel;
                    return window.nativeShow(5, false, true);
                }
                if (command === "session") return { demo: true };
                if (command === "automation_panel") window.panel = args.panel;
                if (command === "automation_claim") {
                    window.claim = args;
                    if (args.busy) return null;
                    if (args.id === "late")
                        await new Promise(resolve => { window.resumeClaim = resolve; });
                    return [window.requestName, Date.now() + (args.id === "expired" ? -1 : 1000)];
                }
                if (command === "automation_applied") window.receipt = args;
                return null;
            },
        };
    });
    await control.goto(server.resolvedUrls.local[0]);
    await control.locator(".hero").waitFor();
    assert.equal(await control.evaluate(() => window.initialPanel.route), "Hidden");
    const tabByName = async (name) => {
        await control.getByRole("button", { name, exact:true }).first().click();
        await control.waitForFunction(route => window.panel.route === route, name);
    };
    const profileRequest = (name, id = "profile") => control.evaluate(async ([value, ticket]) => {
        window.requestName = value;
        await window.nativeAutomation(ticket);
        return window.receipt?.stored;
    }, [name, id]);
    await tabByName("Apps");
    assert.equal(await profileRequest("Desktop"),"Desktop");
    assert.equal(await control.evaluate(() => window.panel.route), "Apps");
    await tabByName("System");
    assert.equal(await profileRequest("Living room"), "Living room");
    const undoAutomation = control.getByRole("button", {name:/Undo profile switch/});
    assert.match(await undoAutomation.innerText(), /Desktop/);
    await undoAutomation.click();
    await control.waitForFunction(() => window.panel.current === "Desktop");
    assert.equal(await undoAutomation.count(), 0);
    assert.equal(await profileRequest("Living room"), "Living room");
    assert.equal(await profileRequest("Desktop","expired"), null);
    assert.equal(await profileRequest("Missing"), null);
    const delayed = profileRequest("Desktop","late");
    await control.waitForFunction(() => !!window.resumeClaim);
    await tabByName("Session");
    await control.evaluate(() => window.resumeClaim());
    assert.equal(await delayed, null);
    await control.locator("header .profile").click();
    await profileRequest("Desktop");
    assert.equal(await control.evaluate(() => window.claim.busy), true);
    await control.keyboard.press("Escape");
    assert.equal(await control.evaluate(() => JSON.parse(localStorage.getItem("profiles.v1")).active), "Living room");
    await control.close();

    const titlePage = await browser.newPage();
    await titlePage.addInitScript(() => {
        window.isTauri = true;
        window.artReads = 0;
        window.gameId = "1";
        window.__TAURI_INTERNALS__ = {
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow();
                if (cmd === "conceal") {
                    window.lastHide = args;
                    return window.nativeHidden();
                }
                if (cmd === "session" && !window.gameId)
                    return { generation: 4, windows: [], demo: false, elevated: false };
                if (cmd === "artwork" && args.banner) {
                    window.artReads++;
                    return "/landscape.png?game=" + args.id;
                }
                if (cmd === "session") return {
                    generation: 1,
                    windows: [{
                        id: window.gameId, title: "Monster Hunter Wilds",
                        process: "MonsterHunterWilds.exe", pid: 1,
                        elevated: false, gameLibrary: !window.client,
                        ...window.client,
                    }],
                    foreground: window.gameId, opening: window.gameId,
                    steam: !window.client, controller: { Slot: 0, Source: "XInputWireless", Level: "Full" }, demo: false, elevated: false,
                };
                if (cmd === "mixer") return {
                    channels: [{pid:1, id:"1", percent:70, active:true}],
                    microphone: {id:"1", muted:true},
                };
                return null;
            },
        };
    });
    await titlePage.goto(server.resolvedUrls.local[0]);
    const title = titlePage.locator(".hero strong");
    for (const height of [684, 964, 1368, 2052]) {
        await titlePage.setViewportSize({width:Math.round(height * 55 / 95),height});
        await title.waitFor();
        assert.equal((await title.textContent()).trim(), "Monster Hunter Wilds");
        await titlePage.waitForFunction(() => {
            const el = document.querySelector(".hero strong");
            return el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight + 1;
        },null,{timeout:2000});
    }
    const art = () => titlePage.locator(".hero").evaluate(el => el.style.getPropertyValue("--game-art"));
    assert.match(await art(), /game=1/);
    await titlePage.evaluate(() => {window.nativeKey("Escape"); window.nativeKey("");});
    await titlePage.locator('article[data-hidden="true"]').waitFor({state:"attached", timeout:2000});
    assert.deepEqual(await titlePage.evaluate(() => window.lastHide), {token:0, input:"controllerBack"});
    assert.match(await art(), /game=1/);
    for (const input of ["escape", "outsideEscape", "outsideClick", "footer"]) {
        await titlePage.evaluate(() => window.nativeShow(2, true));
        if (input === "escape") await titlePage.keyboard.press("Escape");
        else if (input === "footer") await titlePage.locator("footer button").last().click();
        else await titlePage.evaluate(v => window.nativeOutside(2, v === "outsideEscape"), input);
        await titlePage.locator('article[data-hidden="true"]').waitFor({state:"attached", timeout:2000});
        assert.deepEqual(await titlePage.evaluate(() => window.lastHide), {token:2, input});
    }
    await titlePage.evaluate(() => window.nativeShow(2, true));
    assert.match(await art(), /game=1/);
    await titlePage.evaluate(() => window.nativeHidden());
    assert.match(await art(), /game=1/);
    await titlePage.evaluate(() => window.nativeShow(2, true));
    assert.equal(await titlePage.evaluate(() => window.artReads), 1);
    await titlePage.evaluate(() => {window.gameId = "2"; return window.nativeShow(3, true);});
    assert.match(await art(), /game=2/);
    assert.equal(await titlePage.evaluate(() => window.artReads), 2);
    // A stream ends while the panel remains visible without keyboard focus.
    await titlePage.evaluate(() => {
        document.hasFocus = () => false;
        window.dispatchEvent(new Event("blur"));
        window.gameId = null;
    });
    await titlePage.getByText("Choose a window", {exact:true}).waitFor({timeout:6500});
    assert.equal(await art(), "");
    assert.equal(await titlePage.getByText("Steam Overlay", {exact:true}).count(), 0);
    await titlePage.evaluate(() => {
        delete document.hasFocus;
        window.dispatchEvent(new Event("focus"));
        return window.nativeShow(4);
    });
    await titlePage.getByText("Volume mixer", {exact:true}).waitFor({timeout:2500});
    for (const height of [684, 964, 1026, 1368, 2052]) {
        await titlePage.setViewportSize({width:Math.round(height * 55 / 95),height});
        const offset = await titlePage.locator(".strip").evaluate(row => {
            const divider = el => el.getBoundingClientRect().top + parseFloat(getComputedStyle(el, "::before").top);
            const midpoint = (divider(row) + divider(row.nextElementSibling)) / 2;
            return Math.max(...Array.from(row.children, child => {
                const rect = child.getBoundingClientRect();
                return Math.abs(rect.y + rect.height / 2 - midpoint);
            }));
        });
        assert(offset < 1, "Mixer center offset " + offset);
    }
    assert.deepEqual(await titlePage.locator(".song .row svg").evaluateAll(icons =>
        icons.map(icon => getComputedStyle(icon).fill)), ["none", "none"]);
    for (const [process, caption, expected] of [
        ["steamwebhelper.exe", "Steam Big Picture Mode", "Steam Big Picture"],
        ["steamwebhelper.exe", "Steam", "Steam"],
        ["STEAM.EXE", "Big Picture", "Steam Big Picture"],
        ["steam.exe", "", "Steam"],
        ["Playnite.FullscreenApp.exe", "", "Playnite Fullscreen"],
        ["PLAYNITE.DESKTOPAPP.EXE", "Playnite", "Playnite"],
        ["Playnite.BrowserProcess.exe", "Playnite", "Playnite.BrowserProcess"],
        ["Editor.exe", "Steam Big Picture Mode", "Editor"],
    ]) {
        await titlePage.evaluate(([process, title]) => {
            window.gameId = "client";
            window.client = { process, title };
            return window.nativeShow(5, true);
        }, [process, caption]);
        assert.equal((await title.textContent()).trim(), expected);
        const client = expected.split(" ")[0].toLowerCase();
        if (client === "steam" || client === "playnite") {
            assert.match(await art(), new RegExp(client + "[.]webp"));
            await titlePage.evaluate(async name => {
                const image = new Image();
                image.src = "/" + name + ".webp";
                await image.decode();
            }, client);
        }
    }
    // Windows can focus the host without transferring focus to WebView2.
    // A request can repair it, fail, or outlive the original opening.
    await titlePage.evaluate(() => {
        const api = window.__TAURI_INTERNALS__;
        const original = api.invoke;
        window.focusAttempts = [];
        window.focusReports = [];
        window.layoutTokens = [];
        document.hasFocus = () => window.documentFocused;
        api.invoke = async (cmd, args) => {
            if (cmd === "focus_panel_content") {
                window.focusAttempts.push(args.token);
                if (args.token === 51) window.documentFocused = true;
                return;
            }
            if (cmd === "set_side") window.layoutTokens.push(args.token);
            if (cmd === "frame") window.focusReports.push(args);
            return original(cmd, args);
        };
        window.documentFocused = false;
        return window.nativeShow(51, true);
    });
    await titlePage.waitForFunction(() => window.focusReports.length === 1);
    assert.equal(await titlePage.evaluate(() => window.layoutTokens.at(-1)), 51);
    await titlePage.evaluate(() => {
        window.documentFocused = false;
        return window.nativeShow(52, true);
    });
    await titlePage.waitForFunction(() => window.focusReports.length === 2);
    await titlePage.evaluate(async () => {
        await window.nativeShow(53, true);
        window.nativeHidden();
        window.documentFocused = true;
        await window.nativeShow(54, true);
    });
    await titlePage.waitForFunction(() => window.focusReports.length === 3);
    assert.deepEqual(await titlePage.evaluate(() => window.focusAttempts), [51, 52]);
    assert.deepEqual(await titlePage.evaluate(() => window.focusReports), [
        {token:51, webFocus:true}, {token:52, webFocus:false}, {token:54, webFocus:true},
    ]);
    await titlePage.evaluate(() => { delete document.hasFocus; });
    for (const motion of ["no-preference", "reduce"]) {
        await titlePage.emulateMedia({ reducedMotion: motion });
        await titlePage.evaluate(() => window.nativeHidden());
        const panel = titlePage.locator("article");
        assert.equal(await panel.evaluate(el => getComputedStyle(el).opacity), "0");
        await titlePage.evaluate(() => window.nativeShow(6, true));
        const paused = await panel.evaluate(el => {
            const animation = el.getAnimations().find(a => a.animationName === "panel-open");
            if (animation) {
                animation.pause();
                animation.currentTime = 80;
            }
            const style = getComputedStyle(el);
            const result = [Number(style.opacity), style.transform];
            animation?.finish();
            return result;
        });
        assert.equal(paused[1], "none");
        if (motion === "reduce") assert.equal(paused[0], 1);
        else assert(paused[0] > 0 && paused[0] < 1);
        assert.equal(await panel.evaluate(el => getComputedStyle(el).opacity), "1");
    }
    await titlePage.close();
    // Navigating between output pages must not start a stale read mid-write.
    const devices = await browser.newPage({
        viewport: { width: 558, height: 964 },
        reducedMotion: "reduce",
    });
    devices.setDefaultTimeout(2600);
    devices.on("pageerror", e => errors.push(e.message));
    await devices.addInitScript(() => {
        window.isTauri = true;
        const master = window.masterDevice = { id: "tv", pid: 0, percent: 35, muted: false };
        window.__TAURI_INTERNALS__ = {
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow(1);
                if (cmd === "session") return { generation: 1, windows: [], demo: false };
                if (cmd === "mixer") return { channels: [], microphone: null };
                if (cmd === "playback_devices") {
                    const snapshot = {
                        devices: [{ id: "tv", name: "TV" }],
                        defaults: { game: "tv", media: "tv" },
                        master: { ...master },
                    };
                    if (window.finishMasterWrite)
                        await new Promise(resolve => { window.releaseSnapshot = resolve; });
                    return snapshot;
                }
                if (cmd === "change_master") {
                    await new Promise(resolve => { window.finishMasterWrite = resolve; });
                    window.finishMasterWrite = null;
                    return { ...Object.assign(master, args.change) };
                }
                return null;
            },
        };
    });
    await devices.goto(server.resolvedUrls.local[0]);
    const windowsVolume = devices.getByRole("slider", {name: "Windows volume"});
    for (const action of ["volume", "mute"]) {
        await devices.getByRole("button", {name: "Audio output"}).first().click();
        if (action === "volume") {
            await windowsVolume.evaluate(input => {
                input.value = "81";
                input.dispatchEvent(new Event("input", { bubbles: true }));
            });
        } else {
            await devices.getByRole("button", {name: "Mute Windows volume", exact: true}).click();
        }
        await devices.waitForFunction(() => !!window.finishMasterWrite);
        await devices.getByText("Advanced mixer", {exact: true}).click();
        await devices.evaluate(() => window.finishMasterWrite());
        await devices.evaluate(() => window.releaseSnapshot?.());
        await windowsVolume.waitFor();
        if (process.env.GSO_MIXER_SHOT && action === "volume")
            await devices.screenshot({path: process.env.GSO_MIXER_SHOT});
        assert.equal(await windowsVolume.inputValue(), "81");
        if (action === "mute")
            await devices.getByRole("button", {name: "Unmute Windows volume"}).waitFor();
        await devices.getByText("Session", {exact:true}).first().click();
    }
    // The next fresh read still observes changes made outside the overlay.
    await devices.evaluate(() => { window.masterDevice.percent = 62; });
    await devices.getByRole("button", {name: "Audio output"}).first().click();
    assert.equal(await windowsVolume.inputValue(), "62");
    await devices.close();
    const audio = await browser.newPage({
        viewport: { width: 558, height: 964 },
    });
    audio.setDefaultTimeout(2600);
    await audio.goto(server.resolvedUrls.local[0]);
    await audio.getByRole("button", { name: "Audio output" }).click();
    const headset = audio.getByRole("button", { name: "Headset" });
    await headset.click();
    assert.equal(await headset.getAttribute("aria-pressed"), "true");
    await audio
        .getByRole("button", { name: "Mute Windows volume", exact: true })
        .click();
    await audio
        .getByRole("button", { name: "Unmute Windows volume", exact: true })
        .waitFor();
    await audio.getByText("Advanced mixer", { exact: true }).click();
    assert.equal(
        await audio.getByRole("slider", { name: "Windows volume" }).count(),
        1,
    );
    await audio.getByText("Session", { exact: true }).first().click();
    await audio.getByLabel("Media sources").click();
    await audio.getByText("Field recordings").click();
    assert.equal(
        await audio.getByLabel("Next", { exact: true }).isDisabled(),
        true,
    );
    assert.equal(
        await audio.locator(".song b").textContent(),
        "Field recordings",
    );
    await audio.getByLabel("Media sources").click();
    await audio.getByText("Follow Windows").click();
    assert.equal(
        await audio.getByLabel("Next", { exact: true }).isEnabled(),
        true,
    );
    await audio.close();
    const live = await browser.newPage();
    live.setDefaultTimeout(2200);
    live.on("pageerror", (e) => errors.push(e.message));
    await live.addInitScript(() => {
        window.isTauri = true;
        let generation = 0;
        const finish = [];
        window.finishOldCommands = () => {
            if (finish.length !== 3)
                throw Error("Expected three pending commands");
            finish.forEach((resolve) => resolve());
        };
        window.__TAURI_INTERNALS__ = {
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow();
                if (cmd === "gallery") {
                    const total=args.all?101:0;
                    return {album:"Northwind",total,status:null,
                        photos:Array.from({length:Math.min(12,Math.max(0,total-args.offset))},(_,i)=>({
                            id:String(1797188400000-args.offset-i),stamp:String(args.offset+i),folder:"Desktop"
                        }))};
                }
                if (cmd === "preview")
                    return (await fetch("/landscape.png")).arrayBuffer();
                if (cmd === "viewer_bounds") { window.expanded=args.expanded; return; }
                if (cmd === "session")
                    return {
                        generation: ++generation,
                        controller: { Slot: 0, Source: "XInputWireless", Level: "Low" },
                        windows: [],
                        foreground: null,
                        demo: false,
                    };
                if (cmd === "mixer" && window.delayMixer)
                    await new Promise((r) => (window.finishSnapshot = r));
                if (cmd === "microphone" && window.delayMixer)
                    return { id: "mic", muted: true };
                if (cmd === "mixer")
                    return {
                        channels: [],
                        microphone: { id: "mic", muted: false },
                    };
                if (cmd === "playback" && window.delayMixer) {
                    if (args.request) {
                        window.playbackRequest = args.request;
                        return {
                            title: "Paused track",
                            session_id: "session-42",
                            playing: false,
                        };
                    }
                    await new Promise((r) => (window.finishPlayback = r));
                }
                if (cmd === "capture_display" || cmd === "launch" || cmd === "microphone" || args?.request) {
                    await new Promise((resolve) => finish.push(resolve));
                    if (cmd === "microphone") return { id: "mic", muted: true };
                    return {
                        title: "Stale track",
                        session_id: "session-42",
                        playing: false,
                    };
                }
                if (cmd === "playback")
                    return {
                        title: "New track",
                        artist: "Artist",
                        session_id: "session-42",
                        playing: true,
                    };
            },
        };
    });
    await live.goto(server.resolvedUrls.local[0]);
    await live.getByText("Controller battery low").waitFor();
    await live.getByLabel("Play or pause").click();
    const mic = live.getByLabel("Microphone", { exact: true });
    await mic.click();
    await live.getByRole("button", { name: "Screenshot" }).click();
    await live.getByText("No screenshots yet").waitFor();
    await live.getByText("All screenshots", {exact:true}).click();
    await live.getByLabel("Open screenshot 1",{exact:true}).click();
    await live.getByRole("img", { name: "Full screenshot" }).waitFor();
    assert.equal(await live.evaluate(()=>window.expanded),true);
    await live.keyboard.press("PageUp");
    await live.locator(".caption span").getByText("101 / 101",{exact:true}).waitFor();
    await live.keyboard.press("PageDown");
    await live.locator(".caption span").getByText("1 / 101",{exact:true}).waitFor();
    await live.keyboard.press("Escape");
    await live.waitForFunction(()=>window.expanded===false);
    await live.getByRole("button", { name: "Capture this display" }).click();
    await live.keyboard.press("Escape");
    await live.evaluate(() => window.nativeShow());
    await live.evaluate(() => window.finishOldCommands());
    assert.deepEqual(
        [
            await live.locator(".song b").textContent(),
            await mic.getAttribute("title"),
        ],
        ["New track", "Mute microphone"],
    );
    assert.equal(await live.locator("article.hidden").count(), 0);
    await live.evaluate(() => (window.delayMixer = true));
    await live.waitForFunction(() => !!window.finishSnapshot, null, {
        timeout: 5000,
    });
    await mic.click();
    await live.getByLabel("Play or pause").click();
    assert.deepEqual(await live.evaluate(() => window.playbackRequest), [
        "session-42",
        "pause",
    ]);
    await live.evaluate(() => {
        window.finishPlayback();
        window.finishSnapshot();
    });
    assert.equal(await live.locator(".song b").textContent(), "Paused track");
    assert.equal(await mic.getAttribute("title"), "Unmute microphone");
    const steam = await browser.newPage();
    steam.setDefaultTimeout(2400);
    steam.on("pageerror", (e) => errors.push(e.message));
    const steamFixture = () => {
        localStorage.setItem("profiles.v1", JSON.stringify({
            active: "Test",
            profiles: [{ name: "Test", side: "Left", scale: 100, accent: "#ffc038", quick: ["Game Bar"] }],
        }));
        window.isTauri = true;
        window.__TAURI_INTERNALS__ = {
            async invoke(cmd, args) {
                if (cmd === "configure_sounds") {
                    window.soundConfig = args.settings;
                    return;
                }
                if (cmd === "navigation_sound") {
                    (window.cues ??= []).push(args);
                    return;
                }
                if (cmd === "change_access") {
                    window.restartArgs = args;
                    throw new Error("Consent declined");
                }
                if (cmd === "ready") return window.nativeShow(11);
                if (cmd === "frame") window.frameToken = args.token;
                if (cmd === "session" && window.noTarget)
                    return { generation: 14, windows: [], foreground: null, demo: false };
                if (cmd === "launch") throw new Error("Game Bar requires a target");
                if (window.stalled && (cmd === "playback" || cmd === "mixer"))
                    return new Promise(resolve => { window.stalled[cmd] = resolve; });
                if (cmd === "session")
                    return {
                        generation: window.access ? window.opening : window.stalled ? 13 : 11,
                        access: window.access,
                        opening: window.access ? "game" : null,
                        elevated: window.access?.kind === "return",
                        controller: window.testPad === undefined ? { Slot: 0, Source: "WiredOrVirtual", Level: null } : window.testPad,
                        foreground: "game",
                        demo: false,
                        steam: window.detected !== false,
                        windows: [
                            {
                                id: "game",
                                title: "Example",
                                elevated: window.access?.kind === "elevate",
                                pid: 2,
                                process: "Example.exe",
                            },
                        ],
                    };
                if (cmd === "mixer")
                    return {
                        channels: [
                            { id: "tv", pid: 2, percent: 54, muted: false },
                            { id: "desk", pid: 2, percent: 41, muted: true },
                            { id: "chat", pid: 3, percent: 32, muted: false },
                        ],
                        microphone: null,
                    };
                if (cmd === "change_volume") {
                    window.volumeRequest = args;
                    return args.change;
                }
                if (cmd === "act" && args.op === "close")
                    return new Promise((resolve, reject) => {
                        window.finishClose = fail => {
                            window.finishClose = null;
                            if (fail) reject(new Error("obsolete close"));
                            else resolve();
                        };
                    });
                if (cmd === "act") window.sent = args;
            },
        };
    };
    const pads = await browser.newPage();
    pads.setDefaultTimeout(2600);
    pads.on("pageerror", (e) => errors.push(e.message));
    await pads.clock.install();
    await pads.addInitScript(steamFixture);
    await pads.goto(server.resolvedUrls.local[0]);
    await pads.locator(".battery").waitFor();
    const readPad = async (slot, level) => {
        await pads.evaluate(async ({ slot, level }) => {
            window.testPad = slot === null ? null : {
                Slot: slot, Source: level ? "XInputWireless" : "ReadFailed", Level: level,
            };
            await window.nativePadChanged();
        }, { slot, level });
    };
    const lowWarning = pads.getByText("Controller battery low");
    await readPad(0, "Low");
    await lowWarning.waitFor();
    await pads.clock.fastForward(4000);
    await readPad(0, null);
    assert.equal((await pads.locator(".battery").textContent()).trim(), "");
    await readPad(0, "Low");
    assert.equal(await lowWarning.count(), 0);
    await readPad(1, "Low");
    await lowWarning.waitFor();
    await pads.clock.fastForward(4000);
    await readPad(1, "Empty");
    await pads.getByText("Controller battery critical").waitFor();
    await pads.clock.fastForward(4000);
    await readPad(1, "Low");
    assert.equal(await lowWarning.count(), 0);
    await readPad(1, "Empty");
    assert.equal(await pads.getByText("Controller battery critical").count(), 0);
    await readPad(1, "Full");
    await readPad(1, "Low");
    await lowWarning.waitFor();
    await pads.clock.fastForward(4000);
    await readPad(null, null);
    assert.equal(await pads.locator(".battery").count(), 0);
    await readPad(1, "Medium");
    assert.equal((await pads.locator(".battery").textContent()).trim(), "Medium");
    await readPad(1, "Low");
    await lowWarning.waitFor();

    // Losing the pad between press and release cancels the pending shortcut.
    // A new controller must supply its own complete press before dispatch.
    await pads.bringToFront();
    await pads.locator(".hero").focus();
    await pads.evaluate(() => window.nativeKey("y"));
    await pads.evaluate(() => window.nativeKey(null));
    await readPad(null, null);
    await readPad(2, "Medium");
    await pads.evaluate(() => window.nativeKey(""));
    assert.equal(await pads.evaluate(() => window.sent), undefined);
    await pads.evaluate(() => window.nativeKey("y"));
    assert.equal(await pads.evaluate(() => window.sent), undefined);
    await pads.evaluate(() => window.nativeKey(""));
    await pads.waitForFunction(() => window.sent?.op === "steam");
    assert.equal(await pads.evaluate(() => window.sent.id), "game");
    await pads.close();
    await steam.addInitScript(steamFixture);
    await steam.goto(server.resolvedUrls.local[0]);
    await steam.getByText("Steam Overlay", { exact: false }).first().waitFor();
    await steam.setViewportSize({ width: 558, height: 964 });
    await steam.emulateMedia({ reducedMotion: "reduce" });
    for (const fail of [false, true]) {
        await steam.keyboard.press("x");
        await steam.getByRole("button", { name: "Close window…" }).click();
        await steam.getByRole("button", { name: "Confirm" }).click();
        await steam.waitForFunction(() => !!window.finishClose);
        await steam.evaluate(async () => {
            window.nativeHidden();
            await window.nativeShow(11);
        });
        await steam.keyboard.press("x");
        const close = steam.getByRole("button", { name: "Close window…" });
        await close.waitFor();
        await steam.evaluate(reject => window.finishClose(reject), fail);
        if (process.env.GSO_ACTION_SHOT && !fail)
            await steam.screenshot({ path: process.env.GSO_ACTION_SHOT });
        assert.equal(await close.count(), 1, "Late close must preserve the new route");
        assert.equal(await steam.getByText(/obsolete close|Window request sent/).count(), 0);
        await steam.keyboard.press("Escape");
    }
    await steam.getByLabel("Mute App volume", { exact: true }).click();
    assert.deepEqual(await steam.evaluate(() => window.volumeRequest.ids), [
        "desk",
        "tv",
    ]);
    await steam.getByText("Apps", { exact: true }).first().click();
    await steam.getByText("Advanced mixer", { exact: true }).click();
    await steam.locator('[data-channel="desk"] .speaker').click();
    assert.deepEqual(await steam.evaluate(() => window.volumeRequest.ids), [
        "desk",
    ]);
    await steam.getByText("Session", { exact: true }).first().click();
    // Reproduce overlapping writes to the process and a single session. The
    // mock records the final Windows state separately from optimistic values.
    await steam.evaluate(() => {
        const api = window.__TAURI_INTERNALS__;
        window.previousAudioApi = api.invoke;
        window.levels = {desk:41, tv:54, chat:32};
        window.writes = [];
        window.blockAudio = true;
        api.invoke = async (cmd,args) => {
            if (cmd !== "change_volume") return window.previousAudioApi(cmd,args);
            window.writes.push(args);
            if (window.blockAudio) {
                window.blockAudio = false;
                await new Promise((resolve,reject) => {
                    window.finishAudio = fail => fail ? reject("group unavailable") : resolve();
                });
            }
            for (const id of args.ids) window.levels[id] = args.change.percent;
            return args.change;
        };
    });
    const sendLevel = (target, level) => steam.locator(target + " input").evaluate((slider, value) => {
        slider.value = String(value);
        slider.dispatchEvent(new Event("input", { bubbles:true }));
    }, level);
    const showMixer = async () => {
        await steam.getByText("Apps", {exact:true}).first().click();
        await steam.getByText("Advanced mixer", {exact:true}).click();
    };
    const showSession = () => steam.getByText("Session", {exact:true}).first().click();
    await sendLevel(".strip .volume", 35);
    await showMixer();
    await sendLevel('[data-channel="desk"]', 70);
    await sendLevel('[data-channel="desk"]', 81);
    await sendLevel('[data-channel="chat"]', 46);
    assert.equal(await steam.locator('[data-channel="desk"] input').inputValue(), "81");
    await steam.waitForFunction(() => window.levels.chat === 46);
    await steam.evaluate(()=>window.finishAudio(false));
    const liveLevels = () => steam.evaluate(()=>window.levels);
    await steam.waitForFunction(() => window.levels.tv === 35 && window.writes.length >= 3);
    assert.deepEqual(await liveLevels(), {desk:81,tv:35,chat:46});
    assert.equal(await steam.evaluate(()=>window.writes.length),3);
    await steam.evaluate(()=>{window.blockAudio=true;window.writes=[];});
    await sendLevel('[data-channel="desk"]', 63);
    await showSession();
    await sendLevel(".strip .volume", 20);
    await sendLevel(".strip .volume", 51);
    await steam.evaluate(()=>window.finishAudio(false));
    await steam.waitForFunction(()=>window.levels.tv === 51);
    assert.deepEqual(await liveLevels(), {desk:51,tv:51,chat:46});
    assert.equal(await steam.evaluate(()=>window.writes.length),2);
    // Failure of the old write must not discard a valid individual adjustment.
    await steam.evaluate(()=>{window.blockAudio=true;window.writes=[];});
    await sendLevel(".strip .volume", 40);
    await showMixer();
    await sendLevel('[data-channel="tv"]', 75);
    await steam.evaluate(()=>window.finishAudio(true));
    await steam.waitForFunction(()=>window.levels.tv === 75);
    assert.deepEqual(await liveLevels(), {desk:51,tv:75,chat:46});
    await steam.evaluate(()=>{ window.__TAURI_INTERNALS__.invoke = window.previousAudioApi; });
    await showSession();
    await steam.keyboard.press("y");
    assert.deepEqual(await steam.evaluate(() => window.sent), {
        id: "game",
        op: "steam",
        token: 11,
    });
    await steam.evaluate(() => {
        window.sent = null;
        window.detected = false;
        return window.nativeShow(12);
    });
    await steam.keyboard.press("y");
    assert.equal(await steam.evaluate(() => window.sent), null);
    assert.equal(await steam.locator(".store").count(), 0);

    await steam.evaluate(() => {
        window.stalled = {};
        void window.nativeShow(13);
    });
    await steam.waitForFunction(() =>
        window.stalled.mixer && window.stalled.playback && window.frameToken === 13,
        null, { timeout: 2500 });
    await steam.getByRole("button", { name: "Game Bar" }).click({ timeout: 2000 });
    assert.deepEqual(await steam.evaluate(() => window.sent), {
        id: "game", op: "gamebar", token: 13,
    });
    await steam.evaluate(() => {
        window.stalled.mixer({ channels: [], microphone: null });
        window.stalled.playback(null);
        window.stalled = null;
    });
    await steam.evaluate(() => {
        window.noTarget = true;
        window.sent = null;
        return window.nativeShow(14);
    });
    await steam.getByRole("button", { name: "Game Bar" }).click();
    await steam.getByText("Choose a window before opening Game Bar").waitFor({ timeout: 1500 });
    assert.equal(await steam.evaluate(() => window.sent), null);
    await steam.evaluate(() => {
        window.noTarget = false;
        return window.nativeShow(15);
    });
    await steam.setViewportSize({ width: 558, height: 964 });
    await steam.emulateMedia({ reducedMotion: "reduce" });
    await steam.getByRole("button", { name: "System", exact: true }).click();
    await steam.mouse.move(0, 0);
    await steam.locator(".row").filter({ hasText: "XInput" }).waitFor();
    if (process.env.GSO_PAD_SCREENSHOT) {
        await steam.getByRole("status").waitFor({ state: "hidden", timeout: 5000 });
        await steam.locator(".row").filter({ hasText: "XInput" })
            .evaluate((row) => row.scrollIntoView({ block: "center", behavior: "instant" }));
        await steam.screenshot({ path: process.env.GSO_PAD_SCREENSHOT, animations: "disabled" });
    }
    assert.equal((await steam.locator(".battery").textContent()).trim(), "");
    assert.equal(
        await steam.locator(".battery").getAttribute("title"),
        "Battery unavailable. No reliable charge level from Windows.",
    );
    assert.match(
        await steam.locator(".row").filter({ hasText: "XInput" }).textContent(),
        /Battery unavailable/,
    );
    // Keep the same single channel on screen until the new snapshot arrives.
    await steam.evaluate(async () => {
        const api = window.__TAURI_INTERNALS__;
        const original = api.invoke;
        window.opening = 20;
        api.invoke = async (cmd, args) => {
            if (cmd === "session")
                return { ...await original(cmd, args), generation: window.opening };
            if (cmd === "mixer") {
                if (window.delayRead)
                    await new Promise(resolve => { window.resumeRead = resolve; });
                return { channels: [{ id: "tv", pid: 2, percent: 54, muted: false }] };
            }
            if (cmd === "change_volume" && window.delayWrite) {
                window.delayWrite = false;
                return new Promise((resolve, reject) => {
                    window.finishWrite = fail => fail ? reject("obsolete write") : resolve(args.change);
                });
            }
            return original(cmd, args);
        };
        await window.nativeShow(window.opening);
    });
    const reopenLevel = steam.locator('.strip [data-channel="tv"] input');
    const reopenSpeaker = steam.locator('.strip .speaker');
    const setReopenedLevel = value => reopenLevel.evaluate((input, n) => {
        input.value = String(n);
        input.dispatchEvent(new Event("input", { bubbles: true }));
    }, value);
    for (const scenario of ["volume", "mute", "failure"]) {
        await steam.evaluate(() => { window.delayWrite = true; });
        if (scenario === "mute") await reopenSpeaker.click();
        else await setReopenedLevel(35);
        await steam.evaluate(async () => {
            window.nativeHidden();
            window.delayRead = true;
            await window.nativeShow(++window.opening);
        });
        if (scenario === "mute") await reopenSpeaker.click();
        else await setReopenedLevel(81);
        await steam.evaluate(fail => window.finishWrite(fail), scenario === "failure");
        assert.equal(await reopenLevel.inputValue(), scenario === "mute" ? "54" : "81");
        assert.equal(await reopenSpeaker.getAttribute("aria-label"), "Mute App volume");
        assert.equal(await steam.getByText("obsolete write").count(), 0);
        await steam.evaluate(async () => {
            window.delayRead = false;
            window.resumeRead();
            await window.nativeShow(++window.opening);
        });
        assert.equal(await reopenLevel.inputValue(), "54");
    }
    // A write that never finishes must not suppress a fresh mixer snapshot.
    await steam.evaluate(() => { window.delayWrite = true; });
    await setReopenedLevel(29);
    await steam.evaluate(() => window.nativeShow(++window.opening));
    assert.equal(await reopenLevel.inputValue(), "54");
    await steam.evaluate(() => window.finishWrite(false));
    assert.equal(await reopenLevel.inputValue(), "54");
    await steam.evaluate(()=>{window.cues=[];window.delayWrite=false;});
    await setReopenedLevel(70);
    await setReopenedLevel(75);
    await setReopenedLevel(73);
    await setReopenedLevel(73);
    assert.deepEqual(await steam.evaluate(()=>window.cues.filter(x=>x.cue==="slider").map(x=>x.count)),[16,5,2]);
    await steam.bringToFront();
    await steam.getByRole("button", { name: "System", exact: true }).click();
    await steam.getByRole("button", { name: "Preferences", exact: true }).click();
    const windowsStart = steam.getByRole("button", { name: /^Start with Windows/ });
    await steam.evaluate(() => {
        const api = window.__TAURI_INTERNALS__;
        const previous = api.invoke;
        window.startupRequests = [];
        window.startupState = "Blocked";
        api.invoke = async (cmd, args) => {
            if (cmd !== "startup") return previous(cmd, args);
            window.startupRequests.push(args.enabled);
            if (window.startupState === "Conflict") throw "Another shortcut uses this name.";
            if (args.enabled === false) return "Off";
            return window.startupState;
        };
    });
    await steam.keyboard.press("Escape");
    await steam.getByRole("button", { name: "Preferences", exact: true }).click();
    const removeStartup = steam.getByRole("button", { name: "Remove startup shortcut" });
    await removeStartup.waitFor();
    assert.equal(await windowsStart.getAttribute("aria-pressed"), "false");
    await steam.evaluate(() => window.startupState = "On");
    await windowsStart.click();
    await removeStartup.waitFor({ state: "detached" });
    assert.equal(await windowsStart.getAttribute("aria-pressed"), "true");
    await steam.evaluate(() => window.startupState = "Blocked");
    await steam.keyboard.press("Escape");
    await steam.getByRole("button", { name: "Preferences", exact: true }).click();
    await removeStartup.focus();
    await steam.keyboard.press("Enter");
    await removeStartup.waitFor({ state: "detached" });
    assert.ok(await windowsStart.evaluate(node => node === document.activeElement));
    assert.equal(await windowsStart.getAttribute("aria-pressed"), "false");
    await steam.evaluate(() => window.startupState = "Conflict");
    await windowsStart.click();
    await steam.getByText("Another shortcut uses this name.").waitFor();
    await windowsStart.click();
    assert.deepEqual(await steam.evaluate(() => window.startupRequests), [null, null, null, false, true, null]);
    await steam.getByRole("button", { name: /^Navigation sounds/ }).click();
    await steam.evaluate(() => {
        const write = Storage.prototype.setItem;
        Storage.prototype.setItem = function(key, value) {
            if (key === "navigation.sounds") throw new DOMException("Storage full", "QuotaExceededError");
            write.call(this, key, value);
        };
        window.restoreWrites = () => Storage.prototype.setItem = write;
    });
    const allSounds = steam.getByRole("button", { name: /^All sounds/ });
    await allSounds.click();
    await steam.getByText("Could not save sound settings for the next restart").waitFor();
    assert.equal(await steam.evaluate(() => window.soundConfig.enabled), false);
    assert.equal(await steam.getByRole("button", { name: /^Preview /, disabled: true }).count(), 4);
    await steam.evaluate(() => window.restoreWrites());
    await allSounds.click();
    assert.equal(await steam.evaluate(() => window.soundConfig.enabled), true);
    await steam.keyboard.press("Escape");
    await steam.keyboard.press("Escape");
    // Exercise the same pointer messages a Tauri Channel receives, including
    // a disconnected controller during a drag and late events after reopening.
    await steam.evaluate(() => {
        const api = window.__TAURI_INTERNALS__;
        const previous = api.invoke;
        window.trials = [];
        window.stoppedTrials = [];
        api.transformCallback = callback => {
            let index = 0;
            window.trials.push(message => callback({index:index++, message}));
            return window.trials.length;
        };
        api.invoke = async (cmd, args) => {
            if (cmd === "start_pointer_trial") {
                window.pointerSettings = args.settings;
                if (window.unplugged) throw "Connect a controller to test Mouse Mode.";
                return;
            }
            if (cmd === "stop_pointer_trial") {
                window.stoppedTrials.push(args.request);
                return;
            }
            return previous(cmd, args);
        };
    });
    await steam.getByRole("button", {name:"System", exact:true}).click();
    await steam.getByRole("button", {name:/Controller shortcuts/}).click();
    await steam.getByRole("button", {name:/Mouse Mode/}).click();
    const startTest = () => steam.getByRole("button", {name:"Test controls"}).click();
    await startTest();
    await steam.waitForFunction(() => window.trials.length === 1);
    assert.deepEqual(await steam.evaluate(()=>window.pointerSettings), {
        sensitivity:100,deadzone:20,scroll:100,acceleration:true,invert:false,swapAb:false,swapXy:false,
    });
    const dragTarget = () => steam.evaluate(() => {
        const sample = {kind:"move", x:0, y:0, wheelX:0, wheelY:0, left:true, right:false};
        window.trials.at(-1)(sample);
        window.trials.at(-1)({...sample, x:75, y:15, wheelX:-2, wheelY:3});
    });
    await dragTarget();
    await steam.getByText("Dragging", {exact:true}).waitFor();
    await steam.getByText("Scroll -2 / 3").waitFor();
    assert.equal(await steam.locator(".target").evaluate(el=>el.style.left), "65%");
    await steam.evaluate(()=>window.trials.at(-1)({kind:"cancelled"}));
    await steam.getByText(/Test stopped/).waitFor();
    await startTest();
    await steam.waitForFunction(()=>window.trials.length === 2);
    await steam.evaluate(() => {
        window.trials[0]({kind:"cancelled"});
        window.trials[1]({kind:"keyboard"});
    });
    await steam.getByRole("heading", {name:"Test keyboard"}).waitFor();
    await steam.getByRole("button", {name:"q", exact:true}).click();
    await steam.getByRole("button", {name:"Accept",exact:true}).click();
    await steam.waitForFunction(()=>window.trials.length === 3);
    assert.equal(await steam.locator("p.text").textContent(), "q");
    await dragTarget();
    await steam.evaluate(()=>window.nativeHidden());
    await steam.waitForFunction(()=>window.stoppedTrials.length === 3);
    assert.deepEqual(await steam.evaluate(()=>window.stoppedTrials),[1,2,3]);
    await steam.evaluate(()=>window.nativeShow(++window.opening));
    await steam.evaluate(()=>window.trials[2]({kind:"keyboard"}));
    assert.equal(await steam.locator(".board,main .keys").count(),0);
    await steam.getByRole("button", {name:"System",exact:true}).click();
    await steam.getByRole("button", {name:/Controller shortcuts/}).click();
    await steam.getByRole("button", {name:/Mouse Mode/}).click();
    await steam.evaluate(()=>{window.unplugged=true});
    await startTest();
    await steam.getByText("Connect a controller to test Mouse Mode.").waitFor();
    await steam.keyboard.press("Escape");
    await steam.keyboard.press("Escape");
    // Match the Tauri channel contract without touching any real display.
    await steam.evaluate(() => {
        const api = window.__TAURI_INTERNALS__;
        const previous = api.invoke;
        window.hdrAnswers = [];
        api.transformCallback = callback => {
            window.hdrReady = callback;
            return 123;
        };
        api.invoke = async (cmd, args) => {
            if (cmd === "display_details") return [{
                id: "tv", route: "tv-path", host: true, name: "TV", resolution: "3840×2160",
                hz: 120, hdr: "Off", writable: true,
            }];
            if (cmd === "preview_hdr") {
                window.hdrStart = [args.token, args.route, args.enabled];
                return new Promise(resolve => {
                    window.hdrDone = resolve;
                    window.hdrReady({ index: 0, message: 15 });
                });
            }
            if (cmd === "answer_hdr") {
                window.hdrAnswers.push(args);
                window.hdrDone(args.keep);
                return;
            }
            return previous(cmd, args);
        };
    });
    await steam.getByRole("button", { name: "System", exact: true }).click();
    await steam.getByRole("button", { name: /Display details/ }).click();
    await steam.getByRole("button", { name: "Turn HDR on" }).click();
    await steam.getByRole("button", { name: "Try change" }).click();
    await steam.getByText("Keep HDR on?").waitFor();
    const hdrToken = await steam.evaluate(() => window.opening);
    assert.deepEqual(await steam.evaluate(() => window.hdrStart), [hdrToken, "tv-path", true]);
    await steam.keyboard.press("Escape");
    await steam.waitForFunction(() => window.hdrAnswers.length === 1);
    assert.deepEqual(await steam.evaluate(() => window.hdrAnswers), [{ token: hdrToken, request: 123, keep: false }]);
    const access = (kind, instance) => steam.evaluate(async ([kind, instance]) => {
        window.access = {kind, instance, window: "game"};
        await window.nativeShow(++window.opening);
    }, [kind, instance]);
    // A document can have focus even while Windows still directs input to the
    // elevated game. An acknowledgement must never itself request elevation.
    await steam.bringToFront();
    await steam.evaluate(async () => {
        const api = window.__TAURI_INTERNALS__;
        const invoke = api.invoke;
        window.visiblePrompts = [];
        window.paintedHolds = [];
        api.invoke = (cmd, args) => {
            if (cmd === "guide_hold_visible") {
                window.paintedHolds.push(args);
                return Promise.resolve();
            }
            if (cmd === "guide_prompt_visible") {
                window.visiblePrompts.push(args);
                return Promise.resolve();
            }
            return invoke(cmd, args);
        };
        window.access = {kind: "elevate", instance: "blocked", window: "game"};
        await window.nativeShow(++window.opening, true, false, true);
        await window.nativeGuidePrompt(window.opening-1, "game", "offer");
        await window.nativeGuidePrompt(window.opening, "other", "offer");
    });
    assert.equal(await steam.locator("dialog").isVisible(), false);
    await steam.evaluate(() => window.nativeGuidePrompt(window.opening,"game","offer"));
    await steam.waitForFunction(() => window.visiblePrompts.length === 1);
    const activeOpening = await steam.evaluate(()=>window.opening);
    assert.deepEqual(await steam.evaluate(()=>window.visiblePrompts), [{token:activeOpening,id:"game"}]);
    const instruction = steam.locator("dialog .guidePrompt");
    await instruction.getByText("Hold Guide for 1 second").waitFor();
    await steam.evaluate(() => {
        for(const key of ["ArrowDown", "Enter", "", "x", "", "Escape", ""]) window.nativeKey(key);
        window.nativeFocusConfirmed(window.opening-1);
        window.nativeAccessHold(window.opening, 1, false, "holding");
    });
    const holdBanner = steam.locator(".accessHold");
    await steam.getByText("Hold Guide to run as administrator").waitFor();
    await steam.waitForFunction(() => window.paintedHolds.length === 1);
    assert.deepEqual(await steam.evaluate(() => window.paintedHolds.at(-1)), {token: activeOpening, press: 1});
    await steam.evaluate(() => window.nativeAccessHold(window.opening-1,1,false,"clear"));
    assert.ok(await holdBanner.isVisible());
    await steam.evaluate(() => window.nativeAccessHold(window.opening,1,false,"clear"));
    assert.equal(await holdBanner.isVisible(),false);
    await steam.evaluate(() => window.nativeAccessHold(window.opening,2,true,"holding"));
    await steam.getByText("Hold Guide to return to standard mode").waitFor();
    await steam.waitForFunction(() => window.paintedHolds.length === 2);
    assert.deepEqual(await steam.evaluate(() => window.paintedHolds.at(-1)), {token: activeOpening, press: 2});
    await steam.evaluate(() => window.nativeAccessHold(window.opening,1,false,"cancelled"));
    assert.ok((await holdBanner.innerText()).includes("standard mode"));
    await steam.keyboard.press("Enter");
    assert.equal(await steam.evaluate(()=>window.restartArgs), undefined);
    await steam.evaluate(() => window.nativeAccessHold(window.opening,2,true,"starting"));
    await steam.getByText("Returning to standard mode…").waitFor();
    await steam.evaluate(() => window.nativeAccessHold(window.opening,2,true,"cancelled"));
    await steam.getByText("Restart cancelled").waitFor();
    await steam.evaluate(async () => {
        window.nativeHidden();
        await window.nativeGuidePrompt(window.opening,"game","offer");
        await window.nativeShow(++window.opening,true,false,true);
        await window.nativeGuidePrompt(window.opening-1,"game","release");
        window.nativeFocusConfirmed(window.opening);
    });
    await steam.getByText("Not now", {exact: true}).click();
    assert.equal(await steam.evaluate(()=>window.visiblePrompts.length),1);
    assert.equal(await steam.evaluate(()=>window.restartArgs),undefined);
    await access("elevate", "one");
    await steam.getByText("Not now", {exact: true}).click();
    await access("elevate", "one");
    assert.equal(await steam.locator("dialog").isVisible(), false);
    await access("elevate", "two");
    await steam.getByRole("button", {name: "Restart as administrator"}).click();
    await steam.waitForFunction(() => window.restartArgs?.id === "game");
    await access("return", "two");
    await steam.getByRole("button", {name: "Return to standard mode"}).click();
    await steam.waitForFunction(() => window.restartArgs?.id === null);
    // A rejected return still leaves the manual action available, even when
    // the automatic prompt has already been dismissed for this game.
    await access("return", "two");
    assert.equal(await steam.locator("dialog").isVisible(), false);
    await steam.evaluate(() => {
        delete window.restartArgs;
        const api = window.__TAURI_INTERNALS__;
        const previous = api.invoke;
        api.invoke = (cmd, args) => {
            if (cmd !== "change_access") return previous(cmd, args);
            (window.standardRequests ??= []).push(args);
            return new Promise((_resolve, reject) => {
                window.rejectReturn = () => reject("Windows desktop unavailable.");
            });
        };
    });
    await steam.bringToFront();
    await steam.getByRole("button", { name: "System", exact: true }).click();
    const returnButton = steam.getByRole("button", { name: "Return to standard mode" });
    await returnButton.focus();
    await steam.evaluate(() => window.nativeKey("Enter"));
    assert.equal(await steam.evaluate(() => window.standardRequests), undefined);
    await steam.evaluate(() => window.nativeKey(""));
    await steam.waitForFunction(() => window.standardRequests?.length === 1);
    assert.equal(await returnButton.isDisabled(), true);
    assert.deepEqual(await steam.evaluate(() => window.standardRequests), [
        { id: null, token: await steam.evaluate(() => window.opening) },
    ]);
    await steam.evaluate(() => window.rejectReturn());
    await steam.getByText("Windows desktop unavailable.", { exact: true }).waitFor();
    assert.equal(await returnButton.isEnabled(), true);
    await returnButton.click();
    await steam.waitForFunction(() => window.standardRequests.length === 2);
    await steam.evaluate(() => window.rejectReturn());
    await steam.getByRole("button", { name: "Session", exact: true }).click();
    // Waiting for the documents directory must not trap the controller or
    // reopen a cancelled file picker when an older read finishes.
    await steam.evaluate(() => {
        const api = window.__TAURI_INTERNALS__;
        const previous = api.invoke;
        window.fileReads = [];
        window.fileWrites = [];
        api.invoke = (command, args) => {
            if (command === "import_themes")
                return new Promise((resolve, reject) => window.fileReads.push({ resolve, reject }));
            if (command === "export_theme")
                return new Promise(resolve => window.fileWrites.push({ resolve, args }));
            return previous(command, args);
        };
    });
    const themeButton = (name) => steam.getByRole("button", { name, exact: true }).first();
    await themeButton("System").click();
    await themeButton("Appearance").click();
    await themeButton("Mint").click();
    await themeButton("Library").click();
    await themeButton("Export theme").click();
    await steam.keyboard.press("Enter");
    assert.equal(await steam.evaluate(() => window.fileWrites.length), 1);
    await steam.evaluate(() => window.fileWrites[0].resolve("Theme.json"));
    await themeButton("Import theme").click();
    await steam.waitForFunction(() => window.fileReads.length === 1);
    await steam.keyboard.press("Escape");
    await themeButton("Import theme").click();
    await steam.waitForFunction(() => window.fileReads.length === 2);
    await steam.evaluate(() => {
        const value = JSON.parse(window.fileWrites[0].args.data);
        window.fileReads[1].resolve([
            ["Theme-03439c.json", JSON.stringify({ ...value, name: "Forest" })],
            ["invalid.json", JSON.stringify({ ...value, layout: ["Audio"] })],
            ["broken.json", "{"],
        ]);
    });
    const forest = steam.getByRole("button", { name: /Forest/ });
    await forest.waitFor();
    await steam.evaluate(() => window.fileReads[0].resolve([]));
    await steam.waitForTimeout(40);
    assert.equal(await forest.count(), 1);
    assert.equal(await steam.locator("main button:disabled").count(), 2);
    assert.equal(await steam.evaluate(() => localStorage.getItem("themes.v1")), null);
    await steam.keyboard.press("ArrowDown");
    assert.match(await steam.locator(":focus").innerText(), /Forest/);
    await steam.keyboard.press("Enter");
    await steam.getByRole("button", { name: /Name.*Forest/ }).waitFor();
    assert.equal(await steam.evaluate(() => localStorage.getItem("themes.v1")), null);
    await themeButton("Apply").click();
    const importedThemes = await steam.evaluate(() => JSON.parse(localStorage.getItem("themes.v1")));
    assert.equal(importedThemes.length, 1);
    assert.equal(importedThemes[0].name, "Forest");
    assert.equal(importedThemes[0].colors.accent, "#75e5b6");
    await themeButton("Appearance").click();
    await themeButton("Library").click();
    await themeButton("Import theme").click();
    await steam.waitForFunction(() => window.fileReads.length === 3);
    await steam.evaluate(() => {
        const value = JSON.parse(window.fileWrites[0].args.data);
        window.fileReads[2].resolve([["again.json", JSON.stringify({ ...value, name: "Forest" })]]);
    });
    await forest.click();
    await steam.getByRole("button", { name: /Name.*Forest 1/ }).waitFor();
    await themeButton("Cancel").click();
    assert.deepEqual(await steam.evaluate(() => JSON.parse(localStorage.getItem("themes.v1"))), importedThemes);
    await themeButton("Appearance").click();
    await themeButton("Library").click();
    await themeButton("Import theme").click();
    await steam.waitForFunction(() => window.fileReads.length === 4);
    await themeButton("Apps").click();
    await steam.evaluate(() => window.fileReads[3].reject(new Error("late failure")));
    await steam.waitForTimeout(40);
    assert.equal(await steam.getByText("Theme folder unavailable").count(), 0);
    await p.bringToFront();
    await p.evaluate(() => localStorage.clear());
    await p.reload();
    await click("System");
    await click("Appearance");
    await click("Ice");
    await click("Cancel");
    assert.equal(await p.evaluate(() => localStorage.getItem("themes.v1")), null);
    await click("Appearance");
    await click("Mint");
    await p.locator('[data-color="accent"]').click();
    await p.locator(".field:focus").waitFor();
    // A held trigger must stop on blur even if the device never sends zero.
    const readOpacity = () => p.locator(".channel b").last().innerText();
    await p.evaluate(()=>window.nativePressure(-8));
    await p.waitForFunction(()=>document.querySelectorAll(".channel b")[1].textContent.trim() !== "100%");
    await p.evaluate(()=>window.dispatchEvent(new Event("blur")));
    const stoppedOpacity = await readOpacity();
    await p.waitForTimeout(200);
    assert.equal(await readOpacity(), stoppedOpacity);
    await p.evaluate(()=>window.dispatchEvent(new Event("focus")));
    const padTap = (button) => p.evaluate(k => {
        window.nativeKey(k);
        window.nativeKey("");
    }, button);
    await padTap("y");
    assert.match(await p.locator(":focus").innerText(), /Add favorite/);
    await padTap("Enter");
    const savedColor = await p.locator(".swatches button").first().getAttribute("aria-label");
    await padTap("ArrowDown");
    assert.equal(await p.locator(":focus").getAttribute("aria-label"), savedColor);
    await padTap("Escape");
    await p.locator(".field:focus").waitFor();
    await padTap("PageDown");
    await padTap("y");
    await padTap("ArrowDown");
    await padTap("Enter");
    await p.locator(".field:focus").waitFor();
    await p.getByText(savedColor,{exact:true}).waitFor();
    await padTap("x");
    await p.getByRole("heading", {name:"Hex color"}).waitFor();
    await padTap("Escape");
    await p.locator(".field:focus").waitFor();
    await click("Cancel");
    await click("Apply");
    await p.waitForFunction(() => localStorage.getItem("themes.v1"));
    await p.reload();
    await p.locator("article.themed").waitFor();
    await key("F9");
    await click("Confirm");
    await p.locator("article.themed").waitFor({state:"detached"});
    assert.equal(await p.evaluate(() => JSON.parse(localStorage.getItem("themes.v1")).length), 1);
    assert.deepEqual(errors, []);
    await verifyUpdates(browser, server.resolvedUrls.local[0]);
    await verifyGallery(browser, server.resolvedUrls.local[0]);
    await verifyPlaynite(browser, server.resolvedUrls.local[0]);
    await verifyProfiles(browser, server.resolvedUrls.local[0]);
    await verifyAppearance(browser, server.resolvedUrls.local[0]);
    await verifyDisplays(browser, server.resolvedUrls.local[0]);
    console.log(
        "Three tabs, five sizes, audio, navigation and confirmation checks passed.",
    );
} finally {
    await browser.close();
    await server.close();
}
