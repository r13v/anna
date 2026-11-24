const native = browser.runtime.connectNative("com.r13v.anna")
let selection

async function report(request, details) {
	const response = await browser.runtime.sendNativeMessage("com.r13v.anna", {
		...details,
		id: request.id,
		port: request.port,
	})
	if (!response?.ok)
		throw new Error(response?.error || "Anna could not receive the capture.")
}

async function clearPicker(request) {
	if (!request?.tab) return

	// The document may already be gone during cancellation.
	await browser.tabs
		.sendMessage(request.tab, { type: "anna-stop", id: request.id })
		.catch(() => {})
}

async function start(id, port) {
	const previous = selection
	const request = { id, port }
	selection = request
	await clearPicker(previous)
	if (selection !== request) return

	try {
		const [tab] = await browser.tabs.query({
			active: true,
			lastFocusedWindow: true,
		})
		if (selection !== request) return
		if (!tab || !(await browser.windows.get(tab.windowId)).focused) {
			if (selection === request) selection = undefined
			return
		}
		if (selection !== request) return
		if (!tab.url) {
			throw new Error(
				"Allow Anna to access this website in Safari’s extension settings.",
			)
		}
		if (!tab.id || !/^https?:\/\//.test(tab.url)) {
			throw new Error("Open a regular web page in Safari to select an element.")
		}

		request.tab = tab.id
		request.window = tab.windowId
		await browser.tabs.executeScript(tab.id, { file: "picker.js", frameId: 0 })
		if (selection !== request) return
		const result = await browser.tabs.sendMessage(
			tab.id,
			{ type: "anna-start", id },
			{ frameId: 0 },
		)
		if (!result?.ok) throw new Error("Safari did not start the element picker.")
		if (selection !== request) return

		await report(request, { ready: true })
	} catch (error) {
		if (selection !== request) return
		selection = undefined
		await clearPicker(request)
		await report(request, { error: error.message || String(error) })
	}
}

function onNativeMessage({ name, userInfo }) {
	if (name === "anna-start") {
		const validRequest =
			typeof userInfo?.id === "string" && Number.isInteger(userInfo.port)
		if (validRequest) start(userInfo.id, userInfo.port).catch(console.error)

		return
	}
	if (name !== "anna-stop" || selection?.id !== userInfo?.id) return

	cancelSelection()
}

function cancelSelection() {
	const request = selection
	selection = undefined
	clearPicker(request).catch(console.error)
}

function onPickerMessage(message, sender, respond) {
	const request = selection
	if (!request || request.picked) return false

	const matchesSelection =
		message.id === request.id &&
		sender.tab?.id === request.tab &&
		sender.frameId === 0
	const isPickerResult =
		message.type === "anna-picked" || message.type === "anna-cancelled"
	if (!matchesSelection || !isPickerResult) return false

	request.picked = true
	finish(request, message, sender).then(
		() => respond({ ok: true }),
		(error) => respond({ error: error.message }),
	)

	return true
}

async function finish(request, message, sender) {
	const { id, tab, window } = request
	const { target } = message
	let result
	try {
		if (message.type === "anna-cancelled")
			throw new Error("Selection cancelled.")
		const [before] = await browser.tabs.query({
			active: true,
			windowId: window,
		})
		const sameTabBefore =
			before?.id === tab &&
			before.url === target.url &&
			sender.url === before.url
		if (!sameTabBefore || !(await browser.windows.get(window)).focused) {
			throw new Error(
				"The selected tab changed before capture. Select the element again.",
			)
		}

		const image = await browser.tabs.captureVisibleTab(window, {
			format: "png",
		})
		const [after] = await browser.tabs.query({
			active: true,
			windowId: window,
		})
		const sameTabAfter = after?.id === tab && after.url === before.url
		if (!sameTabAfter || !(await browser.windows.get(window)).focused) {
			throw new Error(
				"The selected tab changed during capture. Select the element again.",
			)
		}
		if (selection !== request) return
		const outlined = await browser.tabs.sendMessage(
			tab,
			{ type: "anna-show-outline", id },
			{ frameId: 0 },
		)
		if (!outlined?.ok) throw new Error("Safari lost the selected element.")

		result = { ...target, image }
	} catch (error) {
		if (selection !== request) return
		selection = undefined
		await clearPicker(request)
		result = { error: error.message || String(error) }
	}
	try {
		await report(request, result)
	} catch (error) {
		if (selection === request) {
			selection = undefined
			await clearPicker(request)
		}
		throw error
	}
}

native.onMessage.addListener(onNativeMessage)
native.onDisconnect.addListener(cancelSelection)
browser.runtime.onMessage.addListener(onPickerMessage)
