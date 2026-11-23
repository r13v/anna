const {test} = require("node:test");
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const vm = require("node:vm");
const {setImmediate} = require("node:timers/promises");

const source = readFileSync(new URL("../Safari/background.js", "file://" + __filename), "utf8");
const nextTab = {id: 4, windowId: 7, url: "https://example.com/"};

function browserFixture() {
    const listeners = {};
    const calls = [];
    let tab = nextTab;
    let focused = true;
    let pickerStarts = true;
    const browser = {
        runtime: {
            connectNative: () => ({onMessage: {addListener: fn => listeners.native = fn},
                onDisconnect: {addListener: fn => listeners.disconnect = fn}}),
            sendNativeMessage: async (_app, data) => { calls.push(["report", data]); return {ok: true}; },
            onMessage: {addListener: fn => listeners.content = fn}
        },
        windows: {get: async () => ({focused})},
        tabs: {
            query: async () => [tab],
            executeScript: async id => calls.push(["inject", id]),
            sendMessage: async (id, message) => { calls.push([message.type, id, message.id]); return {ok: pickerStarts}; },
            captureVisibleTab: async id => { calls.push(["capture", id]); return "data:image/png;base64,AAAA"; }
        }
    };
    vm.runInNewContext(source, {browser, console});
    return {calls, listeners, setTab(value) { tab = value; }, blur() { focused = false; },
        rejectPickerStart() { pickerStarts = false; }};
}

function command(fixture, name, id) {
    fixture.listeners.native({name, userInfo: {id, port: 49152}});
}

function pick(fixture, id, url) {
    return new Promise(resolve => {
        const accepted = fixture.listeners.content({type: "anna-picked", id, target: {url, anchor: {x: 120, y: 240}}},
            {tab: nextTab, url, frameId: 0}, resolve);
        if (!accepted) resolve(null);
    });
}

test("start picks the active tab and the click produces one capture", async () => {
    const fixture = browserFixture();
    command(fixture, "anna-start", "one");
    await setImmediate();
    assert.deepEqual(fixture.calls.slice(0, 2), [["inject", 4], ["anna-start", 4, "one"]]);
    assert.equal(fixture.calls[2][1].ready, true);
    await pick(fixture, "one", nextTab.url);
    assert.equal(await pick(fixture, "one", nextTab.url), null);
    assert.deepEqual(fixture.calls.filter(([type]) => type === "capture" || type === "anna-show-outline"),
        [["capture", 7], ["anna-show-outline", 4, "one"]]);
    const [type, report] = fixture.calls.at(-1);
    assert.equal(type, "report");
    assert.deepEqual({...report}, {
        id: "one", port: 49152, url: nextTab.url, anchor: {x: 120, y: 240}, image: "data:image/png;base64,AAAA"
    });
    command(fixture, "anna-stop", "one");
    assert.deepEqual(fixture.calls.at(-1), ["anna-stop", 4, "one"]);
});

test("cancelling before the tab query prevents script injection", async () => {
    const fixture = browserFixture();
    command(fixture, "anna-start", "one");
    command(fixture, "anna-stop", "one");
    await setImmediate();
    assert.deepEqual(fixture.calls, []);
});

test("a changed active tab is rejected before capture", async () => {
    const fixture = browserFixture();
    command(fixture, "anna-start", "one");
    await setImmediate();
    fixture.setTab({id: 5, windowId: 7, url: "https://example.org/"});
    await pick(fixture, "one", nextTab.url);
    assert.equal(fixture.calls.find(call => call[0] === "capture"), undefined);
    assert.match(fixture.calls.at(-1)[1].error, /tab changed/);
});

test("an unfocused Safari profile does not inject or answer", async () => {
    const fixture = browserFixture();
    fixture.blur();
    command(fixture, "anna-start", "one");
    await setImmediate();
    assert.deepEqual(fixture.calls, []);
});

test("an unacknowledged picker is cancelled and reported", async () => {
    const fixture = browserFixture();
    fixture.rejectPickerStart();
    command(fixture, "anna-start", "one");
    await setImmediate();
    assert.deepEqual(fixture.calls[2], ["anna-stop", 4, "one"]);
    assert.match(fixture.calls.at(-1)[1].error, /did not start/);
    assert.equal(fixture.calls.some(call => call[1]?.ready), false);
});
