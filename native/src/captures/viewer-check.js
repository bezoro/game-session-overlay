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
        await invoke("finish_viewer_check", { passed: true, report: "12 verified 4K cycles (ms): " + durations });
    } catch (error) {
        await invoke("finish_viewer_check", { passed: false, report: String(error) });
    }
})();
