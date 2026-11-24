const hostName = "com.r13v.anna.chrome"
const reconnectAlarm = "anna-connect"
const reconnectDelayMinutes = 0.5
let native
let selection

function connect() {
	if (native) return

	const port = chrome.runtime.connectNative(hostName)
	native = port

	function onCommand(message) {
		if (native !== port) return

		if (message.type === "start") start(message.id, port).catch(console.error)
		if (message.type === "stop" && selection?.id === message.id) cancel()
	}

	function onDisconnect() {
		const reason = chrome.runtime.lastError?.message
		if (native !== port) return

		native = undefined
		cancel()
		if (reason) console.info("Anna:", reason)
		chrome.alarms.create(reconnectAlarm, {
			delayInMinutes: reconnectDelayMinutes,
		})
	}

	port.onMessage.addListener(onCommand)
	port.onDisconnect.addListener(onDisconnect)
}

function stopPicker(request) {
	if (request?.tab === undefined) return

	// The document may already be gone during cancellation.
	const stop = chrome.tabs
		.sendMessage(
			request.tab,
			{ type: "anna-stop", id: request.id },
			{ frameId: 0 },
		)
		.catch(() => {})

	return stop
}

function cancel() {
	const request = selection
	selection = undefined
	stopPicker(request)
}

async function start(id, port) {
	const previous = selection
	const request = { id, port }
	selection = request
	await stopPicker(previous)
	if (selection !== request) return

	try {
		const [tab] = await chrome.tabs.query({
			active: true,
			lastFocusedWindow: true,
		})
		if (!tab || !(await chrome.windows.get(tab.windowId)).focused) {
			if (selection === request) selection = undefined
			return
		}
		if (selection !== request) return
		if (tab.id === undefined || !/^https?:\/\//.test(tab.url || "")) {
			throw new Error("Open a regular web page in Chrome to select an element.")
		}

		request.tab = tab.id
		request.window = tab.windowId
		await chrome.scripting.executeScript({
			target: { tabId: tab.id, frameIds: [0] },
			files: ["picker.js"],
		})
		if (selection !== request) return
		const result = await chrome.tabs.sendMessage(
			tab.id,
			{ type: "anna-start", id },
			{ frameId: 0 },
		)
		if (selection !== request) return
		if (!result?.ok) throw new Error("Chrome did not start the element picker.")

		port.postMessage({ id, ready: true })
	} catch (error) {
		if (selection !== request) return
		selection = undefined
		await stopPicker(request)
		if (native === port) port.postMessage({ id, error: error.message })
	}
}

async function capture(request, message, sender) {
	const { id, port, tab, window } = request
	const { target } = message

	async function checkTab() {
		const [active] = await chrome.tabs.query({ active: true, windowId: window })
		const sameTab =
			active?.id === tab &&
			active.url === target.url &&
			sender.url === active.url
		if (!sameTab || !(await chrome.windows.get(window)).focused) {
			throw new Error(
				"The selected tab changed during capture. Select the element again.",
			)
		}
	}

	let result
	try {
		if (message.type === "anna-cancelled")
			throw new Error("Selection cancelled.")

		await checkTab()
		const image = await chrome.tabs.captureVisibleTab(window, { format: "png" })
		await checkTab()
		if (selection !== request) return
		const outlined = await chrome.tabs.sendMessage(
			tab,
			{ type: "anna-show-outline", id },
			{ frameId: 0 },
		)
		if (!outlined?.ok) throw new Error("Chrome lost the selected element.")
		result = { ...target, image }
	} catch (error) {
		if (selection !== request) return
		selection = undefined
		await stopPicker(request)
		result = { error: error.message }
	}
	if (native === port) port.postMessage({ id, ...result })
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
	capture(request, message, sender).then(
		() => respond({ ok: true }),
		(error) => respond({ error: error.message }),
	)

	return true
}

chrome.runtime.onMessage.addListener(onPickerMessage)
chrome.alarms.onAlarm.addListener((alarm) => {
	if (alarm.name === reconnectAlarm) connect()
})
chrome.runtime.onStartup.addListener(connect)
connect()
