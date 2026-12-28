import assert from "node:assert/strict";

// The fixture never launches a real program or reads a drive.
export async function verifyPlaynite(browser, url) {
    const page = await browser.newPage({ viewport: { width: 558, height: 964 }, reducedMotion: "reduce" });
    const errors = [];
    page.setDefaultTimeout(4000);
    page.on("pageerror", e => errors.push(e.message));
    await page.addInitScript(() => {
        window.isTauri = true;
        window.launchRequests = [];
        window.lookups = [];
        window.focusRequests = [];
        window.__TAURI_INTERNALS__ = {
            async invoke(cmd, args) {
                if (cmd === "ready") return window.nativeShow(23);
                if (cmd === "session") return { generation: 23, demo: false, windows: window.openPlaynite ? [{ id:"active", process:"Playnite.FullscreenApp.exe", title:"Playnite", pid:42 }] : [], foreground: null, elevated: !!window.asAdmin };
                if (cmd === "mixer") return { channels: [], microphone: null };
                if (cmd === "act") { window.focusRequests.push(args); return; }
                if (cmd === "launch") { window.launchRequests.push(args); return; }
                if (cmd !== "playnite_folders") return;
                if (window.unplugged) throw Error("Drive unavailable.");
                const { folder, token } = args;
                if (token !== 23) throw Error("Wrong session");
                window.lookups.push(folder);
                if (folder === "C:\\") {
                    await new Promise(resolve => window.resume = resolve);
                    return { folders: ["Outdated"], installation: null };
                }
                if (folder === "D:\\Blocked") throw Error("Cannot read this folder.");
                const folders = folder === null ? ["C:\\", "D:\\"] : folder === "D:\\"
                    ? ["Blocked", ...Array.from({length:11},(_,i)=>"Folder "+i), "Library"] : [];
                const installation = folder === "D:\\Library" ? { folder, stamp: window.version ?? "original" } : null;
                return { folders, installation };
            }
        };
    });
    const button = name => page.getByRole("button", {name, exact:true});
    const pad = key => page.evaluate(k => {window.nativeKey(k);window.nativeKey("");}, key);
    const focus = async name => {
        await page.waitForFunction(label => document.activeElement?.textContent.trim() === label, name);
    };
    const location = async () => {
        await button("System").click();
        await button("Quick access").click();
        await page.getByRole("button",{name:/Playnite location/}).click();
        await page.getByRole("heading",{name:"Playnite location"}).waitFor();
    };
    try {
        await page.goto(url);
        await location();
        await focus("Browse folders");
        await pad("Enter");
        await focus("C:\\");
        await pad("Enter");
        await page.waitForFunction(() => !!window.resume);
        await pad("Escape");
        await focus("C:\\");
        await pad("ArrowDown");
        await focus("D:\\");
        await pad("Enter");
        await focus("Blocked");
        await page.evaluate(() => window.resume());
        await pad("Enter");
        await page.getByText("Cannot read this folder.").waitFor();
        await pad("Escape");
        await focus("Blocked");
        assert.equal(await button("Outdated").count(), 0);
        for (let step = 0; step < 12; ++step) await pad("ArrowDown");
        await focus("Next");
        await pad("Enter");
        await focus("Library");
        await pad("Enter");
        await focus("Use this folder");
        await pad("Escape");
        await focus("Library");
        await pad("Enter");
        await focus("Use this folder");
        await pad("Enter");
        await focus("Cancel");
        await pad("Escape");
        assert.equal(await page.evaluate(() => localStorage.getItem("playnite.location.v1")), null);
        await button("Use this folder").click();
        await page.evaluate(() => window.unplugged = true);
        await button("Use folder").click();
        await page.getByText("Drive unavailable.").waitFor();
        assert.equal(await button("Use this folder").count(), 0);
        assert.equal(await page.evaluate(() => localStorage.getItem("playnite.location.v1")), null);
        await page.evaluate(() => window.unplugged = false);
        await button("Try again").click();
        await focus("Use this folder");
        await pad("Enter");
        await focus("Cancel");
        await page.evaluate(() => window.version="replacement");
        await button("Use folder").click();
        await page.getByText(/Playnite changed/).waitFor();
        assert.equal(await page.evaluate(() => localStorage.getItem("playnite.location.v1")), null);
        await button("Use this folder").click();
        await focus("Cancel");
        await pad("ArrowRight");
        await focus("Use folder");
        await pad("Enter");
        await page.getByRole("heading",{name:"Quick access"}).waitFor();
        assert.deepEqual(await page.evaluate(() => window.launchRequests), []);
        await page.reload();
        await button("Playnite").click();
        const choice = {folder:"D:\\Library",stamp:"replacement"};
        assert.deepEqual(await page.evaluate(() => window.launchRequests), [{action:"Playnite",token:23,playnite:choice}]);
        await location();
        await page.getByText(choice.folder,{exact:true}).waitFor();
        await button("Use automatic detection").click();
        await page.reload();
        await button("Playnite").click();
        assert.equal(await page.evaluate(() => window.launchRequests[0].playnite), null);
        await page.evaluate(async () => { window.openPlaynite=true;await window.nativeShow(23); });
        await button("Playnite").click();
        assert.deepEqual(await page.evaluate(() => window.focusRequests), [{id:"active", op:"focus", token:23}]);
        assert.equal(await page.evaluate(() => window.launchRequests.length), 1);
        await page.evaluate(async () => { window.asAdmin=true;await window.nativeShow(23); });
        await location();
        assert.equal(await button("Browse folders").count(), 0);
        assert.deepEqual(await page.evaluate(() => window.lookups), []);
        assert.deepEqual(errors, []);
    } finally {
        await page.close();
    }
}
