<script lang="ts">
    import { Delete, ArrowBigUp, Keyboard } from "@lucide/svelte";
    let { destination, send, fallback, local=false, limit=256 }: {
        limit?: number;
        local?: boolean;
        destination?: string;
        send: (text: string) => void;
        fallback: () => void;
    } = $props();
    let text = $state("");
    let upper = $state(false);
    let symbols = $state(false);
    const rows = $derived(symbols
        ? ["1234567890", "@#$%&*()-+", "!?.,:;_=/", "áéíóúãõç"]
        : ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"]);
    function add(key: string) {
        if (text.length + key.length <= limit) text += key;
    }
</script>

<h2>{local ? destination : "Keyboard"}</h2>
{#if !local}<p title={destination}>{destination ? "Type in " + destination : "Previous window unavailable"}</p>{/if}
<output aria-label="Composed text" class:empty={!text}>{text || "Compose text"}</output>
<div class="keys">
    {#each rows as row}
        <div>
            {#each row as letter}
                {@const key = upper ? letter.toUpperCase() : letter}
                <button onclick={() => add(key)}>{key}</button>
            {/each}
        </div>
    {/each}
    <div>
        <button aria-label="Shift" aria-pressed={upper} onclick={() => upper = !upper}><ArrowBigUp /></button>
        <button onclick={() => symbols = !symbols}>{symbols ? "ABC" : "#+="}</button>
        <button class="space" onclick={() => add(" ")}>Space</button>
        <button aria-label="Backspace" onclick={() => text = text.slice(0,-1)}><Delete /></button>
    </div>
</div>
<button class="type" disabled={!text || !destination} onclick={() => send(text)}>{local ? "Accept" : "Type text"}</button>
<button class="row" onclick={fallback}>{#if local}Cancel{:else}<Keyboard />Windows keyboard{/if}</button>

<style>
    p { margin:.35em 0 .7em; opacity:.78; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
    output { display:block; background:var(--composition, #0004); padding:.62em; border:var(--line); border-radius:.55em; white-space:pre; overflow:hidden; text-align:right; }
    output.empty { color:var(--secondary); text-align:left; }
    .keys { margin:.8em 0; display:grid; gap:.23em; }
    .keys div {display:flex; justify-content:center; gap:.22em;}
    .keys button { background-color:var(--key, #ffffff10); height:2.32em; padding:0; flex:1; min-width:0; max-width:2.8em; border-radius:.4em; }
    .keys div:last-child button {max-width:none;}
    .keys .space {flex:2.3;}
    .keys button:hover {background-color:var(--key-hover, #ffffff23);}
    .keys button[aria-pressed=true],.type {color:var(--accent); background-color:color-mix(in srgb, var(--accent) 10%, transparent);}
    .type {width:100%; height:2.55em;}
</style>
