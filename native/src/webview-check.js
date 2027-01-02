(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    async function waitFor(read, label) {
        const limit = performance.now() + 5000;
        do {
            const result = read();
            if (result) return result;
            await new Promise(resolve => setTimeout(resolve, 30));
        } while (performance.now() < limit);
        throw Error("Timeout waiting for " + label + ": " + document.body.innerText.slice(-200));
    }
    const button = label => [...document.querySelectorAll("button")].find(b => b.textContent.trim() === label);
    async function verifyThemes() {
        const click = async label => (await waitFor(() => button(label), label)).click();
        const row = prefix => [...document.querySelectorAll("main button")].find(
            b => b.textContent.trim().startsWith(prefix));
        const themeCount = () => JSON.parse(localStorage.getItem("themes.v1") || "[]").length;
        const before = await invoke("import_themes");
        if (before.length !== 1 || before[0][0] !== "Broken.json")
            throw Error("Expected only the isolated malformed document");
        const stale = await invoke("export_theme", { token: 1, data: "{}" })
            .then(() => null, String);
        if (stale !== "Export unavailable.") throw Error("Stale export accepted");
        await click("System");
        (await waitFor(() => row("Appearance"), "Appearance")).click();
        await click("Mint");
        await click("Library");
        await click("Export theme");
        await waitFor(() => document.querySelector("aside")?.textContent.includes("Saved in Documents"), "file write");
        const files = await invoke("import_themes");
        if (files.length !== 2) throw Error("Unexpected theme file count");
        const [filename, data] = files.find(([name]) => name !== "Broken.json");
        const exported = JSON.parse(data);
        if (!/^Theme-[a-f0-9]{32}\.json$/.test(filename) || exported.colors.accent !== "#75e5b6")
            throw Error("Wrong theme or filename");
        await click("Import theme");
        const entry = () => row(exported.name);
        const theme = await waitFor(entry, "theme preview");
        if (!theme.textContent.includes(filename) || !row("Invalid theme")?.disabled)
            throw Error("File origin missing or invalid theme selectable");
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown" }));
        if (document.activeElement !== theme) throw Error("Selection did not reach theme");
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
        await waitFor(() => row("Name")?.textContent.includes(exported.name), "saved name");
        if (themeCount()) throw Error("Preview saved before Apply");
        await click("Apply");
        await waitFor(() => themeCount() === 1, "theme applied");
        const [applied] = JSON.parse(localStorage.getItem("themes.v1"));
        const profiles = JSON.parse(localStorage.getItem("profiles.v1"));
        if (JSON.stringify(applied) !== JSON.stringify(exported) ||
            profiles.profiles.find(p => p.name === profiles.active)?.theme !== applied.name)
            throw Error("Applied document does not match the export");
        (await waitFor(() => row("Appearance"), "open again")).click();
        await click("Library");
        await click("Import theme");
        (await waitFor(entry, "duplicate import")).click();
        await waitFor(() => row("Name")?.textContent.includes(applied.name + " 1"), "copy");
        await click("Cancel");
        await waitFor(() => row("Appearance"), "cancel copy");
        if (themeCount() !== 1) throw Error("Cancelled copy persisted");
    }
    try {
        await window.nativeShow(0);
        const { photos: [item] } = await invoke("gallery", { all: true, offset: 0 });
        for (const size of ["thumbnail", "viewer"]) {
            const error = await invoke("preview", { token: 1, item, size }).then(() => null, String);
            if (error !== "Session changed.") throw Error("Stale read accepted for " + size);
        }
        (await waitFor(() => button("Screenshot"), "Screenshot")).click();
        const preview = await waitFor(() => document.querySelector('.photos canvas[width="320"][height="180"]'), "thumbnail");
        const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
        const durations = [];
        for (let i = 0; i < 12; ++i) {
            const start = performance.now();
            preview.closest("button").click();
            const canvas = await waitFor(() => document.querySelector('.viewer canvas[width="3840"]'), "4K viewer");
            if (canvas.width !== 3840 || canvas.height !== 2160) throw Error("Unexpected bitmap size");
            ctx.drawImage(canvas, -2222, -999);
            const pixel = ctx.getImageData(0, 0, 1, 1).data.join(",");
            if (pixel !== [(2222 ^ 999) & 255, 138, 111, 255].join(",")) throw Error("Incorrect pixel " + pixel);
            durations.push(Math.round(performance.now() - start));
            document.querySelector(".viewer button").click();
            await waitFor(() => !document.querySelector(".viewer"), "grid");
            if (canvas.width || canvas.height) throw Error("Canvas still has an image");
        }
        await verifyThemes();
        await invoke("finish_webview_check", { passed: true, report: "Theme exchange passed. 12 verified 4K cycles (ms): " + durations });
    } catch (error) {
        await invoke("finish_webview_check", { passed: false, report: String(error) });
    }
})();
