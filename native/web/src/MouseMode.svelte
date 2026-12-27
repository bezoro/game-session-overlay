<script lang="ts">
    import { Channel, invoke } from "@tauri-apps/api/core";
    import { onDestroy, tick } from "svelte";
    import {
        MousePointer2,
        Gamepad2,
        ArrowRight,
        Move,
        ArrowDownUp,
        FlipVertical2,
        Zap,
        Crosshair,
    } from "@lucide/svelte";
    import KeyboardPanel from "./KeyboardPanel.svelte";
    import { focusFirst } from "./navigation";

    const {
        native,
        token,
        swapAB,
        swapXY,
    }: {
        native: boolean;
        token: number;
        swapAB: boolean;
        swapXY: boolean;
    } = $props();
    type MoveSample = {
        kind: "move";
        x: number;
        y: number;
        wheelX: number;
        wheelY: number;
        left: boolean;
        right: boolean;
    };
    type Sample = MoveSample | { kind: "back" | "keyboard" | "cancelled" };
    const levels = [50, 75, 100, 125, 150, 175, 200];
    const zones = [10, 15, 20, 25, 30, 35, 40];
    const storageKey = "controller.pointer";
    const defaults = {
        sensitivity: 100,
        scroll: 100,
        deadzone: 20,
        acceleration: true,
        invert: false,
    };
    function load() {
        try {
            const value = JSON.parse(
                localStorage.getItem(storageKey) ?? "null",
            );
            if (
                levels.includes(value?.sensitivity) &&
                levels.includes(value.scroll) &&
                zones.includes(value.deadzone) &&
                typeof value.acceleration === "boolean" &&
                typeof value.invert === "boolean"
            )
                return {
                    sensitivity: value.sensitivity as number,
                    scroll: value.scroll as number,
                    deadzone: value.deadzone as number,
                    acceleration: value.acceleration as boolean,
                    invert: value.invert as boolean,
                };
        } catch {}
        return { ...defaults };
    }
    let options = $state(load());
    function step(name: keyof typeof defaults) {
        if (name === "acceleration" || name === "invert")
            options[name] = !options[name];
        else {
            const choices = name === "deadzone" ? zones : levels;
            options[name] =
                choices[(choices.indexOf(options[name]) + 1) % choices.length];
        }
        localStorage.setItem(storageKey, JSON.stringify(options));
    }
    let board = $state<HTMLElement>();
    let testing = $state(false),
        typing = $state(false);
    let alive = true,
        serial = 0;
    let request: number | undefined;
    let status = $state(""),
        text = $state("");
    let x = $state(50),
        y = $state(50),
        targetX = $state(50),
        targetY = $state(50);
    let wheelX = $state(0),
        wheelY = $state(0);
    let left = $state(false),
        right = $state(false),
        dragging = $state(false);
    let downX = 0,
        downY = 0,
        moved = false;
    let lastClick: { time: number; x: number; y: number } | undefined;
    const button = $derived(swapAB ? "B" : "A");
    const rightClick = $derived(swapXY ? "Y" : "X");
    const bounds = (n: number) => Math.min(100, Math.max(0, n));
    function move(sample: MoveSample) {
        if (!board) return;
        const width = board.clientWidth,
            height = board.clientHeight;
        if (!width || !height) return;
        x = bounds(x + sample.x / 5);
        y = bounds(y + (sample.y / 5) * (width / height));
        wheelX += sample.wheelX;
        wheelY += sample.wheelY;
        const distance = (px: number, py: number) =>
            Math.hypot(x - px, ((y - py) * height) / width);
        if (sample.left && !left) {
            moved = false;
            downX = x;
            downY = y;
            dragging = distance(targetX, targetY) <= 7;
            status = dragging ? "Hold and move to drag" : "Left down";
        }
        if (left && distance(downX, downY) > 1) moved = true;
        if (dragging && moved) {
            targetX = x;
            targetY = y;
            status = "Dragging";
        }
        if (!sample.left && left) {
            if (moved) {
                status = "Released";
                lastClick = undefined;
            } else {
                const time = performance.now();
                const double =
                    lastClick &&
                    time - lastClick.time < 500 &&
                    distance(lastClick.x, lastClick.y) < 1;
                status = double ? "Double click" : "Left click";
                lastClick = double ? undefined : { time, x, y };
            }
            dragging = false;
        }
        if (!sample.right && right) {
            status = "Right click";
            lastClick = undefined;
        }
        left = sample.left;
        right = sample.right;
    }
    function stop(message = "") {
        serial++;
        if (request !== undefined) {
            void invoke("stop_pointer_trial", { request }).catch(() => {});
            request = undefined;
        }
        left = right = dragging = testing = typing = false;
        status = message;
        lastClick = undefined;
        if (alive) void focusFirst();
    }
    function receive(sample: Sample) {
        if (sample.kind === "move") move(sample);
        else if (sample.kind === "keyboard") {
            stop();
            typing = true;
        } else
            stop(
                sample.kind === "cancelled"
                    ? "Test stopped. Check controller and panel focus."
                    : "",
            );
    }
    async function start(resume = false) {
        if (!alive || testing) return;
        if (!resume) {
            x = y = targetX = targetY = 50;
            wheelX = wheelY = 0;
            text = "";
        }
        status = "Drag the target";
        testing = true;
        typing = false;
        const id = ++serial;
        await tick();
        if (!alive || id !== serial) return;
        board?.scrollIntoView({ block: "nearest" });
        if (!native) return;
        try {
            const events = new Channel<Sample>((sample) => {
                if (alive && serial === id) receive(sample);
            });
            request = events.id;
            await invoke("start_pointer_trial", {
                token,
                settings: { ...options, swapAb: swapAB, swapXy: swapXY },
                events,
            });
            if (id !== serial)
                void invoke("stop_pointer_trial", { request: events.id }).catch(
                    () => {},
                );
        } catch (error) {
            if (id === serial) stop(String(error));
        }
    }
    export function testingControls() {
        return testing;
    }
    export function handleKey(key: string) {
        if (typing && key === "Escape") {
            void start(true);
            return true;
        }
        if (!testing) return false;
        if (key === "Escape") {
            stop();
            return true;
        }
        if (native) return true;
        if (key === "y") {
            receive({ kind: "keyboard" });
            return true;
        }
        const sample: MoveSample = {
            kind: "move",
            x: key === "ArrowLeft" ? -10 : key === "ArrowRight" ? 10 : 0,
            y: key === "ArrowUp" ? -10 : key === "ArrowDown" ? 10 : 0,
            wheelX: 0,
            wheelY: 0,
            left: key === "Enter",
            right: key === "x",
        };
        move(sample);
        if (sample.left || sample.right)
            move({ ...sample, left: false, right: false });
        return true;
    }
    function blur() {
        if (testing || typing) stop("Test stopped. The panel lost focus.");
    }
    onDestroy(() => {
        alive = false;
        stop();
    });
</script>

<svelte:window onblur={blur} />

{#if typing}
    <KeyboardPanel
        local
        destination="Test keyboard"
        send={(value) => {
            text = value;
            void start(true);
        }}
        fallback={() => start(true)}
    />
{:else}
    <h2>Mouse Mode</h2>
    {#if testing}
        <div class="reading">
            <span>{status}</span><small>
                Scroll {Math.round(wheelX)} / {Math.round(wheelY)}
            </small>
        </div>
        <div
            class="board"
            bind:this={board}
            style:background-position={-wheelX * 24 +
                "px " +
                wheelY * 24 +
                "px"}
        >
            <div
                class="target"
                class:dragging
                style:left={targetX + "%"}
                style:top={targetY + "%"}
            >
                <Move />
            </div>
            <span
                class="cursor"
                class:flipX={x > 92}
                class:flipY={y > 82}
                class:held={left || right}
                style:left={x + "%"}
                style:top={y + "%"}
            >
                <MousePointer2 />
            </span>
        </div>
        {#if text}<p class="text">{text}</p>{/if}
        <div class="guide">
            <span>Left stick · Move</span><span>Right stick · Scroll</span>
            <span>{button} · Click / drag</span><span>
                {rightClick} · Right click
            </span>
            <span>D-pad · Nudge</span><span>{button} twice · Double click</span>
            <span>LT · Precision</span><span>RT · Faster</span>
            <span>{swapXY ? "X" : "Y"} · Keyboard</span><span>
                {swapAB ? "A" : "B"} · Stop
            </span>
        </div>
        <button class="row" onclick={() => stop()}>Stop test</button>
    {:else}
        <button class="row start" onclick={() => start()}>
            <Gamepad2 />Test controls<ArrowRight />
        </button>
        <p role="status">
            {status ||
                "Drag the target and check if the game also reacts. This test keeps clicks inside the panel and stops after 90 seconds of inactivity."}
        </p>
        <h3>Pointer</h3>
        <button class="row" onclick={() => step("sensitivity")}>
            <MousePointer2 />Speed<small>{options.sensitivity}%</small>
        </button>
        <button class="row" onclick={() => step("deadzone")}>
            <Crosshair />Deadzone<small>{options.deadzone}%</small>
        </button>
        <button
            class="row"
            aria-pressed={options.acceleration}
            onclick={() => step("acceleration")}
        >
            <Zap />Acceleration<small>
                {options.acceleration ? "On" : "Off"}
            </small>
        </button>
        <h3>Scroll</h3>
        <button class="row" onclick={() => step("scroll")}>
            <ArrowDownUp />Scroll speed<small>{options.scroll}%</small>
        </button>
        <button
            class="row"
            aria-pressed={options.invert}
            onclick={() => step("invert")}
        >
            <FlipVertical2 />Invert scrolling<small>
                {options.invert ? "On" : "Off"}
            </small>
        </button>
    {/if}
{/if}

<style>
    .board {
        height: 10.4em;
        position: relative;
        border: var(--line);
        border-radius: var(--round, 0.65em);
        margin: 0.6em 0;
        overflow: hidden;
        background-color: #0003;
        background-image: radial-gradient(#fff3 1.1px, transparent 1.3px);
        background-size: 1em 1em;
    }
    .target,
    .cursor {
        position: absolute;
        display: grid;
        place-items: center;
    }
    .target {
        transform: translate(-50%, -50%);
        width: 14%;
        aspect-ratio: 1;
        border-radius: 50%;
        border: 0.12em solid var(--accent);
        background: color-mix(in srgb, var(--accent) 20%, transparent);
        color: var(--accent);
    }
    .dragging {
        background: var(--accent);
        color: black;
    }
    .cursor {
        transform: translate(-12%, -12%);
        filter: drop-shadow(0 2px 3px #000);
        color: #202020;
    }
    .cursor.flipX {
        scale: -1 1;
        transform-origin: 0 50%;
    }
    .cursor.flipY {
        scale: 1 -1;
        transform-origin: 50% 0;
    }
    .cursor.flipX.flipY {
        scale: -1 -1;
        transform-origin: 0 0;
    }
    .cursor :global(svg) {
        fill: white;
        stroke: currentColor;
    }
    .held :global(svg) {
        fill: var(--accent);
    }
    .guide {
        display: grid;
        grid-template-columns: 1fr 1fr;
        font-size: 0.88em;
        gap: 0.75em 0.3em;
        padding: 0.6em;
    }
    .reading {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: 0.4em;
    }
    .reading span,
    .start {
        color: var(--accent);
    }
    .start {
        background: #fff1;
    }
    .start :global(svg:last-child) {
        margin-left: auto;
    }
    p {
        font-size: 0.89em;
        line-height: 1.4;
        opacity: 0.86;
        margin: 0.65em;
    }
    .text {
        white-space: nowrap;
        text-overflow: ellipsis;
        overflow: hidden;
    }
</style>
