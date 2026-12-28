export type Photo = { folder: string; id: string; stamp: string | null };

// WebView IPC does not cancel a native read after dispatch. Bound that work
// across gallery mounts and drop obsolete requests while they are still queued.
class PreviewQueue {
    private active = 0;
    private paused = false;
    private waiting = new Set<() => void>();

    constructor(private readonly limit: number) {}

    pause(value: boolean) {
        this.paused = value;
        this.drain();
    }

    read<T>(signal: AbortSignal, load: () => Promise<T>): Promise<T> {
        return new Promise<T>((resolve, reject) => {
            const cancel = () => {
                this.waiting.delete(start);
                reject(signal.reason);
            };
            const start = async () => {
                signal.removeEventListener("abort", cancel);
                this.active++;
                try {
                    resolve(await load());
                } catch (error) {
                    reject(error);
                } finally {
                    this.active--;
                    this.drain();
                }
            };
            if (signal.aborted) return cancel();
            signal.addEventListener("abort", cancel, { once: true });
            this.waiting.add(start);
            this.drain();
        });
    }

    private drain() {
        while (!this.paused && this.active < this.limit) {
            const next = this.waiting.values().next().value;
            if (!next) return;
            this.waiting.delete(next);
            next();
        }
    }
}

// Keep listing, thumbnail and full image work independent. A slow thumbnail
// must not hold up the first full-screen image or navigation to the next page.
export const listings = new PreviewQueue(1);
export const thumbnails = new PreviewQueue(2);
export const viewerImages = new PreviewQueue(1);
