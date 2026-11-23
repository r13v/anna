const native = browser.runtime.connectNative("com.r13v.anna");
let selection;

async function report(request, details) {
    const response = await browser.runtime.sendNativeMessage("com.r13v.anna",
        {...details, id: request.id, port: request.port});
    if (!response?.ok) throw new Error(response?.error || "Anna could not receive the capture.");
}

async function clearPicker(request) {
    if (request?.tab) {
        await browser.tabs.sendMessage(request.tab, {type: "anna-stop", id: request.id}).catch(() => {});
    }
}

async function start(id, port) {
    const previous = selection;
    const request = {id, port};
    selection = request;
    await clearPicker(previous);
    if (selection !== request) return;
    try {
        const [tab] = await browser.tabs.query({active: true, lastFocusedWindow: true});
        if (selection !== request) return;
        if (!tab || !(await browser.windows.get(tab.windowId)).focused) {
            if (selection === request) selection = undefined;
            return;
        }
        if (selection !== request) return;
        if (!tab.url) {
            throw new Error("Allow Anna to access this website in Safari’s extension settings.");
        }
        if (!tab.id || !/^https?:\/\//.test(tab.url)) {
            throw new Error("Open a regular web page in Safari to select an element.");
        }
        request.tab = tab.id;
        request.window = tab.windowId;
        await browser.tabs.executeScript(tab.id, {file: "picker.js", frameId: 0});
        if (selection !== request) return;
        const result = await browser.tabs.sendMessage(tab.id, {type: "anna-start", id}, {frameId: 0});
        if (!result?.ok) throw new Error("Safari did not start the element picker.");
        if (selection !== request) return;
        await report(request, {ready: true});
    } catch (error) {
        if (selection !== request) return;
        selection = undefined;
        await clearPicker(request);
        await report(request, {error: error.message || String(error)});
    }
}

native.onMessage.addListener(message => {
    if (message.name === "anna-start" && typeof message.userInfo?.id === "string"
        && Number.isInteger(message.userInfo.port)) {
        start(message.userInfo.id, message.userInfo.port).catch(console.error);
    } else if (message.name === "anna-stop" && selection?.id === message.userInfo?.id) {
        const request = selection;
        selection = undefined;
        clearPicker(request).catch(console.error);
    }
});
native.onDisconnect.addListener(() => {
    const request = selection;
    selection = undefined;
    clearPicker(request).catch(console.error);
});

browser.runtime.onMessage.addListener((message, sender, respond) => {
    const request = selection;
    if (!request || request.picked || message.id !== request.id || sender.tab?.id !== request.tab || sender.frameId !== 0
        || !["anna-picked", "anna-cancelled"].includes(message.type)) return false;

    request.picked = true;
    finish(request, message, sender).then(() => respond({ok: true}), error => respond({error: error.message}));
    return true;
});

async function finish(request, message, sender) {
    let result;
    try {
        if (message.type === "anna-cancelled") throw new Error("Selection cancelled.");
        const [before] = await browser.tabs.query({active: true, windowId: request.window});
        if (before?.id !== request.tab || before.url !== message.target.url || sender.url !== before.url
            || !(await browser.windows.get(request.window)).focused) {
            throw new Error("The selected tab changed before capture. Select the element again.");
        }
        const image = await browser.tabs.captureVisibleTab(request.window, {format: "png"});
        const [after] = await browser.tabs.query({active: true, windowId: request.window});
        if (after?.id !== request.tab || after.url !== before.url || !(await browser.windows.get(request.window)).focused) {
            throw new Error("The selected tab changed during capture. Select the element again.");
        }
        if (selection !== request) return;
        const outlined = await browser.tabs.sendMessage(request.tab, {type: "anna-show-outline", id: request.id},
            {frameId: 0});
        if (!outlined?.ok) throw new Error("Safari lost the selected element.");
        result = {...message.target, image};
    } catch (error) {
        if (selection !== request) return;
        selection = undefined;
        await clearPicker(request);
        result = {error: error.message || String(error)};
    }
    try {
        await report(request, result);
    } catch (error) {
        if (selection === request) {
            selection = undefined;
            await clearPicker(request);
        }
        throw error;
    }
}
