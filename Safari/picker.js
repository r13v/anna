;(() => {
	if (globalThis.annaPickerInstalled) return

	globalThis.annaPickerInstalled = true
	const metadataLimit = 500
	let stop

	function selector(element) {
		const parts = []
		for (let node = element; node; node = node.parentElement) {
			const idSelector = node.id ? `#${CSS.escape(node.id)}` : null
			if (idSelector && document.querySelectorAll(idSelector).length === 1) {
				parts.unshift(idSelector)
				break
			}

			const tag = CSS.escape(node.localName)
			const siblings = node.parentElement?.children
			if (!siblings) {
				parts.unshift(tag)
				break
			}
			const peers = Array.from(siblings).filter(
				(item) => item.localName === node.localName,
			)
			const position = peers.indexOf(node) + 1
			const segment = peers.length > 1 ? `${tag}:nth-of-type(${position})` : tag
			parts.unshift(segment)
		}

		return parts.join(" > ")
	}

	browser.runtime.onMessage.addListener((message, _sender, respond) => {
		if (message.type === "anna-start") {
			stop?.()
			begin(message.id)
			respond({ ok: true })
			return
		}
		if (!stop || stop.id !== message.id) return

		if (message.type === "anna-stop") stop()
		if (message.type === "anna-show-outline" && stop.show) {
			stop.show()
			respond({ ok: true })
		}
	})

	function selectedTextIn(element) {
		const selection = getSelection()
		if (!selection || selection.isCollapsed) return ""

		const { anchorNode, focusNode } = selection
		if (!element.contains(anchorNode) || !element.contains(focusNode)) return ""

		return selection.toString().slice(0, metadataLimit)
	}

	function sendAfterOverlayPaint(id, target) {
		function sendPicked() {
			browser.runtime
				.sendMessage({ type: "anna-picked", id, target })
				.catch(console.error)
		}

		// Wait for the hidden highlight to paint before the background captures the tab.
		requestAnimationFrame(() => requestAnimationFrame(sendPicked))
	}

	function begin(id) {
		const events = new AbortController()
		const overlay = document.createElement("div")
		overlay.style.cssText =
			"position:fixed;pointer-events:none;z-index:2147483647;" +
			"box-sizing:border-box;border:2px solid #3388ff;background:#3388ff22;display:none"
		document.documentElement.append(overlay)
		let pointer
		let picked
		let showPicked = false

		stop = () => {
			overlay.remove()
			events.abort()
			stop = undefined
		}
		stop.id = id

		function observe(name, handler) {
			window.addEventListener(name, handler, {
				capture: true,
				signal: events.signal,
			})
		}

		function hover() {
			const element =
				picked || (pointer && document.elementFromPoint(pointer.x, pointer.y))
			if (!element?.isConnected || (picked && !showPicked)) {
				overlay.style.display = "none"
				return
			}

			const { x, y, width, height } = element.getBoundingClientRect()
			Object.assign(overlay.style, {
				display: "block",
				left: `${x}px`,
				top: `${y}px`,
				width: `${width}px`,
				height: `${height}px`,
			})
		}

		observe("pointermove", (event) => {
			pointer = { x: event.clientX, y: event.clientY }
			hover()
		})
		observe("scroll", hover)
		observe("resize", hover)

		function suppress(event) {
			if (picked || !event.isTrusted || event.button !== 0) return

			event.preventDefault()
			event.stopImmediatePropagation()
		}
		observe("pointerdown", suppress)
		observe("mousedown", suppress)
		observe("pointerup", suppress)
		observe("mouseup", suppress)
		function pickElement(event) {
			if (picked || !event.isTrusted || event.button !== 0) return

			suppress(event)
			const { clientX, clientY, screenX, screenY } = event
			const element = document.elementFromPoint(clientX, clientY)
			if (!element) return

			const rect = element.getBoundingClientRect()
			const width = innerWidth
			const height = innerHeight
			const left = Math.max(0, rect.left)
			const top = Math.max(0, rect.top)
			const right = Math.min(width, rect.right)
			const bottom = Math.min(height, rect.bottom)
			if (right <= left || bottom <= top) return

			const formField = element.closest("input,textarea,[contenteditable]")
			let label = ""
			if (!formField) {
				const elementLabel =
					element.getAttribute("aria-label") ||
					element.getAttribute("alt") ||
					(element.innerText || "").trim()
				label = elementLabel.slice(0, metadataLimit)
			}

			const path = selector(element)
			const pathTooLong = path.length > metadataLimit
			const longPathNote = "The element selector was too long to include."
			const target = {
				url: location.href,
				title: document.title.slice(0, metadataLimit),
				role: element.getAttribute("role") || element.localName,
				label,
				selector: pathTooLong ? "" : path,
				contextNote: pathTooLong ? longPathNote : "",
				selectedText: formField ? "" : selectedTextIn(element),
				anchor: { x: screenX, y: screenY },
				click: { x: clientX / width, y: clientY / height },
				frame: {
					x: left / width,
					y: top / height,
					width: (right - left) / width,
					height: (bottom - top) / height,
				},
			}

			picked = element
			hover()
			stop.show = () => {
				showPicked = true
				overlay.style.background = "transparent"
				hover()
			}
			sendAfterOverlayPaint(id, target)
		}
		observe("click", pickElement)
		observe("keydown", (event) => {
			if (picked || event.key !== "Escape" || !event.isTrusted) return
			event.preventDefault()
			event.stopImmediatePropagation()
			stop()
			browser.runtime
				.sendMessage({ type: "anna-cancelled", id })
				.catch(console.error)
		})
		observe("pagehide", () => {
			stop()
			if (!picked)
				browser.runtime
					.sendMessage({ type: "anna-cancelled", id })
					.catch(console.error)
		})
	}
})()
