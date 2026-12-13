<script lang="ts">
    import { Volume2, VolumeX } from "@lucide/svelte";
    import type { Channel } from "./desktop";
    let {
        channel,
        label,
        compact = false,
        setLevel,
        mute,
    }: {
        channel: Channel;
        label: string;
        compact?: boolean;
        setLevel: (value: number) => void;
        mute: () => void;
    } = $props();
</script>

<div
    data-channel={channel.id}
    class="volume"
    class:compact
    class:muted={channel.muted}
>
    <button
        class="speaker"
        aria-label={channel.muted ? "Unmute " + label : "Mute " + label}
        onclick={mute}
    >
        {#if channel.muted}<VolumeX />{:else}<Volume2 />{/if}
    </button>
    <label>
        {#if !compact}<b>{label}</b>{/if}
        <output>{channel.percent}%</output>
        <input
            type="range"
            aria-label={label}
            aria-valuetext={channel.percent +
                "%" +
                (channel.muted ? ", muted" : "")}
            min="0"
            max="100"
            step="1"
            value={channel.percent}
            style:--value={channel.percent + "%"}
            oninput={(e) => setLevel(e.currentTarget.valueAsNumber)}
        />
    </label>
</div>
