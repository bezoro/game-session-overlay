import assert from "node:assert/strict";

export async function verifyProfiles(browser, url) {
    await verifyProfileAudio(browser, url);
    const p = await browser.newPage({viewport:{width:558,height:964}, reducedMotion:"reduce"});
    const errors = [];
    p.on("pageerror", e => errors.push(e.message));
    p.setDefaultTimeout(3500);
    await p.addInitScript(() => {
        const original = Storage.prototype.setItem;
        Storage.prototype.setItem = function(key, value) {
            if (key === "profiles.v1" && window.refuseProfiles)
                throw new DOMException("Storage unavailable", "QuotaExceededError");
            original.call(this, key, value);
        };
    });
    const pad = key => p.evaluate(k => { window.nativeKey(k); window.nativeKey(""); }, key);
    const button = name => p.getByRole("button", { name, exact:typeof name === "string" });
    const tile = name => p.locator(".tile").filter({ hasText:name });
    const snapshot = () => p.evaluate(() => JSON.parse(localStorage.getItem("profiles.v1")));
    const undo = button(/^Undo profile switch/);
    try {
        await p.goto(url);
        await button("System").click();
        assert.equal(await undo.count(), 0);
        await tile("Desktop").click();
        await button("Quick access").click();
        await button("Game Bar").click();
        await pad("Escape");
        await button(/^Edit profile/).click();
        assert.equal(await p.locator(":focus").getAttribute("aria-label"),"Profile name");
        await pad("Enter");
        await p.getByRole("heading",{name:"Profile name"}).waitFor();
        assert.equal(await p.locator(":focus").innerText(), "1");
        await pad("Enter");
        await pad("Escape");
        assert.equal(await p.getByLabel("Profile name").inputValue(),"Desktop");
        await pad("Enter");
        await p.getByRole("heading",{name:"Profile name"}).waitFor();
        await pad("ArrowRight");
        await pad("Enter");
        await pad("ArrowDown");
        await pad("Enter");
        for(let step=0; step<4; ++step) await pad("ArrowDown");
        assert.equal(await p.locator(":focus").innerText(),"Accept");
        await pad("Enter");
        assert.equal(await p.locator(":focus").innerText(),"Rename");
        assert.equal(await p.getByLabel("Profile name").inputValue(),"2w");
        assert.equal((await snapshot()).active,"Desktop");
        await p.evaluate(() => window.refuseProfiles = true);
        await pad("Enter");
        await p.getByText("Could not save the profile name").waitFor();
        assert.equal((await snapshot()).active,"Desktop");
        await p.evaluate(() => window.refuseProfiles = false);
        await p.getByLabel("Profile name").fill("Desk setup");
        await button("Rename").click();
        await pad("Escape");
        await tile("Desk setup").click();
        await pad("ArrowDown");
        assert.match(await p.locator(":focus").innerText(), /Undo profile switch/);
        await pad("Enter");
        assert.equal((await snapshot()).active, "Living room");
        assert.deepEqual((await snapshot()).profiles[1].quick, ["Playnite", "Steam", "Game Bar"]);
        assert.equal((await snapshot()).profiles[0].quick, undefined);
        assert.equal(await undo.count(), 0);
        assert.equal(await p.locator(".tile:focus").innerText(), "Living room");
        await p.reload();
        await p.locator("header .profile").click();
        await p.locator(".menu button").filter({hasText:"Desk setup"}).click();
        await button("System").click();
        assert.match(await undo.innerText(), /Living room/);
        await p.evaluate(() => window.refuseProfiles = true);
        await undo.click();
        await p.getByText("Could not save the profile selection").waitFor();
        assert.equal((await snapshot()).active, "Desk setup");
        assert.equal(await p.locator("header .profile").innerText(), "Desk setup");
        await button("New").click();
        assert.equal(await p.locator(".tile").count(), 2);
        await p.evaluate(() => window.refuseProfiles = false);
        await button("Delete Living room").click();
        await button("Cancel").click();
        assert.equal(await undo.count(), 1);
        await button("Delete Living room").click();
        await button("Confirm").click();
        assert.equal(await undo.count(), 0);
        assert(await button("Delete Desk setup").isDisabled());
        await button("New").click();
        assert.equal((await snapshot()).active, "Profile 1");
        await button("Delete Profile 1").click();
        await button("Confirm").click();
        assert.equal((await snapshot()).active, "Desk setup");
        assert.equal(await undo.count(), 0);
        await p.evaluate(() => {
            const data = JSON.parse(localStorage.getItem("profiles.v1"));
            data.profiles[0].scale = 150;
            localStorage.setItem("profiles.v1",JSON.stringify(data));
        });
        await p.reload();
        assert.equal(await p.locator("header .profile").innerText(), "Desk setup");
        await button("System").click();
        await button(/^Edit profile/).click();
        assert.equal(await p.locator("main").evaluate(m => m.scrollWidth - m.clientWidth), 0);
        assert.equal(await button("Rename").evaluate(b => b.scrollWidth - b.clientWidth), 0);
        await button("Open name keyboard").click();
        await button("w").focus();
        for (let i=0;i<25;i++) await pad("Enter");
        assert.equal(await p.locator("output").innerText(), "w".repeat(24));
        await button("Accept").click();
        await pad("Enter");
        assert.equal((await snapshot()).active, "w".repeat(24));
        assert.deepEqual(errors, []);
    } finally {
        await p.close();
    }
}

// These calls use an in-memory Windows audio fixture. Never change a real default.
async function verifyProfileAudio(browser, url) {
    const p = await browser.newPage({viewport:{width:558,height:964}, reducedMotion:"reduce"});
    const errors = [];
    p.setDefaultTimeout(3500);
    p.on("pageerror", e => errors.push(e.message));
    await p.addInitScript(() => {
        window.isTauri = true;
        const devices = [
            { id:"a", name:"Speaker" },
            { id:"b", name:"Soundbar" },
            { id:"tv", name:"TV" },
        ];
        const defaults = {game:"a",media:"b"};
        const master = {id:"a",pid:0,percent:40,active:false,muted:true};
        const level = { before:0.62, applied:0.35 };
        const undo = { previous:{...defaults}, output:"tv", level };
        window.calls = [];
        localStorage.setItem("profiles.v1", JSON.stringify({
            active:"TV profile",
            profiles:[{name:"TV profile",side:"Left",scale:100,accent:"#ffc038",
                output:{id:"tv",name:"TV",volume:35}}]
        }));
        window.__TAURI_INTERNALS__ = {
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow(51);
                if (cmd === "session") return {generation:51,demo:false,windows:[],foreground:null};
                if (cmd === "mixer") return {channels:[],microphone:null};
                if (cmd === "playback_devices")
                    return structuredClone({devices, defaults, master});
                if (cmd === "apply_profile_audio") {
                    window.calls.push([cmd,JSON.parse(JSON.stringify(args))]);
                    if (window.delay) await new Promise(resolve => window.resume = resolve);
                    Object.assign(defaults,{game:"tv",media:"tv"});
                    Object.assign(master,{id:"tv",percent:35});
                    return {undo,volumeConfirmed:true};
                }
                if (cmd === "undo_profile_audio") {
                    window.calls.push([cmd,JSON.parse(JSON.stringify(args))]);
                    if (window.unplugged) {
                        await new Promise(resolve => window.retry = resolve);
                        throw "Output disconnected. Reconnect it and try again.";
                    }
                    Object.assign(defaults,undo.previous);
                    Object.assign(master,{id:"a",percent:40});
                    return window.result ?? "complete";
                }
                if (cmd === "change_master" || cmd === "select_output") throw Error("Unguarded change");
            }
        };
    });
    const button = name => p.getByRole("button", { name, exact:typeof name === "string" });
    const pad = key => p.evaluate(k => { window.nativeKey(k); window.nativeKey(""); }, key);
    const recorded = () => p.evaluate(() => window.calls);
    const restore = button(/^Undo profile audio/);
    try {
        await p.goto(url);
        await button("System").click();
        await button(/^Edit profile/).click();
        await button("Apply audio").click();
        await pad("Escape");
        assert.deepEqual(await recorded(), []);
        await button("Apply audio").click();
        await p.evaluate(() => window.delay = true);
        await button("Confirm").click();
        await p.waitForFunction(() => !!window.resume);
        assert.equal(await button("Apply audio").isDisabled(),true);
        await p.evaluate(() => window.resume());
        await restore.waitFor();
        assert.equal(await p.locator(":focus").innerText(), "Apply audio");
        assert.deepEqual(await recorded(), [["apply_profile_audio",{
            expected:{game:"a",media:"b"}, id:"tv",percent:35,token:51,
        }]]);
        await restore.click();
        assert.equal(await p.locator(":focus").innerText(), "Cancel");
        assert.match(await p.getByRole("dialog").innerText(), /Speaker for games and Soundbar for media/);
        assert.match(await p.getByRole("dialog").innerText(), /TV to 62%/);
        await pad("Enter");
        assert.equal((await recorded()).length, 1);
        await p.evaluate(() => window.unplugged = true);
        await restore.click();
        await pad("ArrowRight");
        await pad("Enter");
        await p.waitForFunction(() => !!window.retry);
        await p.evaluate(() => window.retry());
        await p.getByText(/Reconnect it/).waitFor();
        assert.match(await p.locator(":focus").innerText(), /Undo profile audio/);
        assert(await restore.isEnabled());
        assert.deepEqual((await recorded())[1], ["undo_profile_audio",{
            token:51,undo:{previous:{game:"a",media:"b"},output:"tv",level:{ before:0.62, applied:0.35 }},
        }]);
        await p.evaluate(() => {window.unplugged = false; window.result = "keptVolume";});
        await restore.click();
        await button("Restore").click();
        await p.getByText("Kept your newer volume setting").waitFor();
        assert.equal(await restore.count(), 0);
        assert.match(await p.locator(":focus").innerText(), /Audio output/);
        assert.equal((await recorded()).length, 3);
        // A delayed completion cannot take focus back after the user moves.
        await p.evaluate(() => window.resume = null);
        await button("Apply audio").click();
        await button("Confirm").click();
        await p.waitForFunction(() => !!window.resume);
        await p.getByLabel("Profile name").focus();
        await p.evaluate(() => window.resume());
        await restore.waitFor();
        assert.equal(await p.locator(":focus").getAttribute("aria-label"), "Profile name");
        await p.evaluate(() => window.result = "keptOutputs");
        await restore.click();
        await button("Restore").click();
        await p.getByText("Outputs changed. Kept your current audio.").waitFor();
        assert.equal(await restore.count(), 0);
        assert.deepEqual(errors, []);
    } finally {
        await p.close();
    }
}
