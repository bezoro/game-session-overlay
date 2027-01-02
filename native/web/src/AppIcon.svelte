<script lang="ts">
    import { invoke } from "@tauri-apps/api/core";
    import Brand from "./Brand.svelte";
    let {id, name, demo}: {id:string; name:string; demo:boolean} = $props();
    let icon = $state<string | null>(null);
    $effect(() => {
        let active = true;
        icon = null;
        if (!demo) invoke<string | null>("artwork", {id, banner:false}).then(src => {
            if (active) icon = src;
        }).catch(() => {});
        return () => {active = false;};
    });
</script>
{#if icon}
    <img alt="" src={icon} onerror={() => icon = null} />
{:else}
    <Brand {name} />
{/if}
