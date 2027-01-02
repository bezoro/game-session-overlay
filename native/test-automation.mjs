// Run against a disposable host with its PID, never against a daily profile.
// The Windows wrapper owns the host and its WebView storage.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";

const [cli, identity, mode] = process.argv.slice(2);
const offline = mode === "offline";
const pid = offline ? 0 : Number(identity);
assert.ok(cli && Number.isInteger(pid) && ["demo", "interactive", "persisted", "live", "offline"].includes(mode));

function command(...args) {
    const child = spawnSync(cli, args, { encoding:"utf8", windowsHide:true, timeout:8500 });
    if (child.error) throw child.error;
    assert.ok(child.stdout, child.stderr);
    const reply = JSON.parse(child.stdout);
    const ok = ["Snapshot","Completed","DryRun"].includes(reply.Outcome);
    assert.equal(child.status, ok ? 0 : reply.Outcome === "Unknown" ? 3 : 1);
    return reply;
}

let initial;
for (let attempt = 0; attempt < 100; attempt++) {
    initial = command("status");
    if (offline || initial.Outcome !== "Unavailable") break;
    await delay(100);
}
const state = initial.Snapshot;
if (offline) {
    assert.equal(initial.Outcome, "Unavailable", "Run this check without an automation host.");
} else {
    assert.equal(initial.Outcome, "Snapshot", initial.Reason);
    assert.equal(state.Pid, pid);
    assert.equal(state.Visible, false);
    assert.deepEqual(state.Diagnostics, {Enabled:mode !== "persisted", DroppedEvents:0, WriteFailures:0});
    assert.equal(state.Route, "Hidden");
    assert.equal(state.Demo, mode !== "live");
}
const server = spawn(cli, ["mcp"], { stdio:["pipe","pipe","inherit"], windowsHide:true });
const exited = once(server, "exit");
const lines = createInterface({ input:server.stdout })[Symbol.asyncIterator]();
let seq = 0;

function write(method, params, id) {
    server.stdin.write(JSON.stringify({ jsonrpc:"2.0", id, method, params }) + "\n");
}

async function rpc(method, params) {
    write(method, params, ++seq);
    const limit = setTimeout(() => server.kill(), 8500);
    try {
        const {value, done} = await lines.next();
        assert.ok(!done, "MCP ended before returning a reply");
        const response = JSON.parse(value);
        assert.equal(response.id, seq);
        assert.equal(response.error, undefined, response.error?.message);
        return response.result;
    } finally { clearTimeout(limit); }
}

async function tool(name, args = {}) {
    const result = await rpc("tools/call", { name, arguments:args });
    const value = result.structuredContent;
    assert.ok(value?.Outcome, name);
    const ok = ["Snapshot","Completed","DryRun"].includes(value.Outcome);
    assert.equal(!!result.isError, !ok, name);
    return value;
}

async function check() {
    const init = await rpc("initialize", {protocolVersion:"2025-11-25", capabilities:{},
        clientInfo:{name:"native-verification", version:"1"}});
    assert.equal(init.serverInfo.version, offline ? identity : state.Version);
    write("notifications/initialized", {});
    const names = (await rpc("tools/list", {})).tools.map(t => t.name).sort();
    assert.deepEqual(names, ["get_status", "list_actions", "list_targets", "get_trace", "get_result",
        "cancel_action", "execute_action", "get_media", "get_audio", "get_controller"].sort());
    assert.deepEqual(await tool("get_status"), initial);
    if (offline) {
        assert.equal((await tool("execute_action", { actionId:"overlay-show" })).Outcome, "Unavailable");
        console.log("Offline CLI, MCP handshake, discovery and refusal passed.");
        return;
    }
    const actions = await tool("list_actions");
    assert.deepEqual(command("actions"), actions);
    assert.ok(actions.Snapshot.Actions.some(a=>a.Id === "profile:Desktop"));
    const dry = await tool("execute_action", {actionId:"overlay-show"});
    assert.equal(dry.Outcome, "DryRun");
    assert.equal(dry.Dispatched, false);
    assert.equal(command("status").Snapshot.Visible, false);
    assert.equal(command("execute", "session-select", "--target", "missing", "--dry-run").Outcome, "Rejected");
    assert.equal((await tool("cancel_action", {requestId:"missing"})).Outcome, "Rejected");
    assert.equal((await tool("get_result", {requestId:"missing"})).Outcome, "Unavailable");
    const targets = (await tool("list_targets")).Snapshot.Targets;
    for (const channel of ["stable","testing"]) {
        const actionId = "updates-" + channel;
        assert.ok(actions.Snapshot.Actions.some(a => a.Id === actionId && a.ReadOnly));
        assert.equal((await tool("execute_action", { actionId })).Outcome, "DryRun");
        assert.equal(command("execute", actionId, "--dry-run").Outcome, "DryRun");
        if (mode !== "live" || process.env.GSO_TEST_PUBLIC_RELEASES !== "1") continue;
        const first = command("execute", actionId);
        const second = await tool("execute_action", { actionId, dryRun: false });
        assert.equal(first.Outcome, "Snapshot", first.Reason);
        assert.deepEqual(second, first);
        assert.equal(first.Snapshot.Channel, channel);
        assert.ok(first.Snapshot.Releases.every(r => r.channel === channel && r.digest.length === 64));
        console.log(channel, "native releases", first.Snapshot.Releases.length);
    }
    for (const id of ["controller","audio","media"]) {
        const read = await tool("get_" + id);
        const second = command("execute", id+"-get");
        assert.equal(second.Outcome, read.Outcome);
        if (mode === "live") {
            assert.ok(["Snapshot","Unavailable"].includes(read.Outcome));
            console.log(id === "controller" ? JSON.stringify(read) : id + " " + read.Outcome);
        } else {
            assert.equal(read.Outcome,"Unavailable");
        }
    }
    if (mode === "live") {
        if (targets.length) {
            const id = targets[0].Id;
            const selection = await tool("execute_action",{actionId:"session-select",targetId:id,dryRun:false});
            assert.equal(selection.Outcome,"Completed", selection.Reason);
            assert.equal(command("status").Snapshot.SessionTargetId,id);
            assert.equal(command("execute","session-clear").Outcome,"Completed");
            assert.equal((await tool("get_status")).Snapshot.SessionTargetId,null);
        }
        console.log("Live providers checked. Windows discovered", targets.length);
        return;
    }
    assert.deepEqual(targets, []);
    if (mode === "persisted") {
        assert.equal(state.Profile,"Desktop");
        console.log("Hidden profile persisted through a new WebView process.");
        return;
    }
    assert.equal(state.Profile,"Living room");
    const original = state.Revision;
    const select = command("execute", "profile:Desktop", "--revision", String(original));
    assert.equal(select.Outcome,"Completed", JSON.stringify(select));
    assert.equal(select.Dispatched,true);
    assert.equal((await tool("get_status")).Snapshot.Profile,"Desktop");
    assert.deepEqual(await tool("get_result", {requestId:select.RequestId}),select);
    assert.equal(command("execute","profile:Living room","--revision",String(original)).Outcome,"Rejected");
    assert.equal((await tool("execute_action",{actionId:"profile:missing",dryRun:false})).Outcome,"Rejected");
    assert.equal(command("status").Snapshot.Profile,"Desktop");
    assert.equal(command("status").Snapshot.Visible,false);
    assert.equal((await tool("execute_action",{actionId:"profile:Living room",dryRun:false})).Outcome,"Completed");
    assert.equal(command("status").Snapshot.Profile,"Living room");
    if (mode === "interactive") {
        const opened = await tool("execute_action",{ actionId:"overlay-show",dryRun:false });
        assert.equal(opened.Outcome,"Completed",JSON.stringify(opened));
        assert.equal(command("status").Snapshot.Route,"Session");
        assert.equal(command("execute","overlay-show").Dispatched,false);
        assert.equal(command("execute","profile:Desktop").Outcome,"Completed");
        assert.equal(command("status").Snapshot.Visible,true);
        const hidden = command("execute","overlay-hide");
        assert.equal(hidden.Outcome,"Completed",JSON.stringify(hidden));
        assert.equal((await tool("get_status")).Snapshot.Visible,false);
        assert.deepEqual(command("result",hidden.RequestId),hidden);
    } else {
        assert.equal(command("execute","profile:Desktop").Outcome,"Completed");
    }
    assert.equal(command("execute","overlay-hide").Dispatched,false);
    assert.equal(command("status").Snapshot.Profile,"Desktop");
    assert.deepEqual(await tool("get_trace"),command("trace"));
    console.log("CLI and MCP receipts, discovery, dry runs, session guards and profile changes passed", mode);
}

try {
    await check();
} finally {
    server.stdin.end();
    const limit = setTimeout(() => server.kill(), 3000);
    const [code] = await exited;
    clearTimeout(limit);
    assert.equal(code,0,"MCP must stop at EOF");
}
