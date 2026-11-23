const {test} = require("node:test");
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const vm = require("node:vm");
const {setImmediate} = require("node:timers/promises");

const source = readFileSync(new URL("../Chrome/background.js", "file://" + __filename), "utf8");
const tab = {id: 4, windowId: 7, url: "https://example.com/"};

function fixture() {
    const listeners = {};
    const calls = [];
    let active = tab;
    const browser = {
        runtime: {
            connectNative: () => ({
                onMessage: {addListener: fn => listeners.native = fn},
                onDisconnect: {addListener: fn => listeners.disconnect = fn},
                postMessage: message => calls.push(["host", message])
            }),
            onMessage: {addListener: fn => listeners.content = fn},
            onStartup: {addListener: () => {}}
        },
        alarms: {create: () => {}, onAlarm: {addListener: () => {}}},
        scripting: {executeScript: async options => calls.push(["inject", options.target.tabId])},
        windows: {get: async () => ({focused: true})},
        tabs: {
            query: async () => [active],
            sendMessage: async (id, message) => { calls.push([message.type, id]); return {ok: true}; },
            captureVisibleTab: async id => { calls.push(["capture", id]); return "data:image/png;base64,AAAA"; }
        }
    };
    vm.runInNewContext(source, {chrome: browser, console});
    return {calls, listeners, changeTab() { active = {...tab, id: 5}; }};
}

function pick(state, id) {
    return new Promise(resolve => {
        const handled = state.listeners.content({type: "anna-picked", id, target: {url: tab.url}},
            {tab, url: tab.url, frameId: 0}, resolve);
        if (!handled) resolve(null);
    });
}

test("Chrome arms the active tab, then reports one capture", async () => {
    const state = fixture();
    state.listeners.native({type: "start", id: "one"});
    await setImmediate();
    assert.equal(state.calls[2][1].ready, true);
    await pick(state, "one");
    assert.equal(await pick(state, "one"), null);
    assert.deepEqual(state.calls[3], ["capture", 7]);
    assert.deepEqual(state.calls[4], ["anna-show-outline", 4]);
    assert.equal(state.calls[5][1].image, "data:image/png;base64,AAAA");
    state.listeners.native({type: "stop", id: "one"});
    assert.deepEqual(state.calls.at(-1), ["anna-stop", 4]);
});

test("cancelling an armed selection ignores a late click", async () => {
    const state = fixture();
    state.listeners.native({type: "start", id: "one"});
    await setImmediate();
    state.listeners.native({type: "stop", id: "one"});
    assert.deepEqual(state.calls.at(-1), ["anna-stop", 4]);
    assert.equal(await pick(state, "one"), null);
    assert.equal(state.calls.some(([type]) => type === "capture"), false);
});

test("switching the tab rejects the capture", async () => {
    const state = fixture();
    state.listeners.native({type: "start", id: "one"});
    await setImmediate();
    state.changeTab();
    await pick(state, "one");
    assert.equal(state.calls.some(([type]) => type === "capture"), false);
    assert.match(state.calls.at(-1)[1].error, /tab changed/);
});
