<script lang="ts">
    import { siSteam, siSpotify, siDiscord } from "simple-icons";
    import { AppWindow } from "@lucide/svelte";
    let { name }: { name: string } = $props();
    let logo = $derived(
        name.includes("steam")
            ? siSteam
            : name.includes("spotify")
              ? siSpotify
              : name.includes("discord")
                ? siDiscord
                : null,
    );
</script>

{#if logo}<svg
        style:color={logo === siSpotify
            ? "#1ed760"
            : logo === siDiscord
              ? "#8995ff"
              : "inherit"}
        viewBox="0 0 24 24"
        aria-hidden="true"
        fill="currentColor"
    >
        <path d={logo.path} />
    </svg>
{:else if name.includes("playnite")}<span class="playniteGlyph" aria-hidden="true"></span>
{:else}<AppWindow />{/if}
