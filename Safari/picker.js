(() => {
    if (globalThis.annaPickerInstalled) return;
    globalThis.annaPickerInstalled = true;
    let stop;

    function selector(element) {
        const parts = [];
        for (let node = element; node; node = node.parentElement) {
            if (node.id && document.querySelectorAll("#" + CSS.escape(node.id)).length === 1) {
                parts.unshift("#" + CSS.escape(node.id));
                break;
            }
            const tag = CSS.escape(node.localName);
            const siblings = node.parentElement?.children;
            if (!siblings) {
                parts.unshift(tag);
                break;
            }
            const peers = Array.from(siblings).filter(item => item.localName === node.localName);
            parts.unshift(peers.length > 1 ? tag + ":nth-of-type(" + (peers.indexOf(node) + 1) + ")" : tag);
        }
        return parts.join(" > ");
    }

    browser.runtime.onMessage.addListener((message, _sender, respond) => {
        if (message.type === "anna-start") {
            stop?.();
            begin(message.id);
            respond({ok: true});
        } else if (stop?.id === message.id) {
            if (message.type === "anna-stop") stop();
            if (message.type === "anna-show-outline" && stop.show) {
                stop.show();
                respond({ok: true});
            }
        }
    });

    function begin(id) {
        const events = new AbortController();
        const overlay = document.createElement("div");
        overlay.style.cssText = "position:fixed;pointer-events:none;z-index:2147483647;"
            + "box-sizing:border-box;border:2px solid #3388ff;background:#3388ff22;display:none";
        document.documentElement.append(overlay);
        let pointer;
        let picked;
        let showPicked = false;

        stop = () => {
            overlay.remove();
            events.abort();
            stop = undefined;
        };
        stop.id = id;

        function observe(name, handler) {
            window.addEventListener(name, handler, {capture: true, signal: events.signal});
        }

        function hover() {
            const element = picked || (pointer && document.elementFromPoint(pointer.x, pointer.y));
            if (!element?.isConnected || (picked && !showPicked)) {
                overlay.style.display = "none";
                return;
            }
            const rect = element.getBoundingClientRect();
            Object.assign(overlay.style, {display: "block", left: rect.x + "px", top: rect.y + "px",
                width: rect.width + "px", height: rect.height + "px"});
        }

        observe("pointermove", event => {
            pointer = {x: event.clientX, y: event.clientY};
            hover();
        });
        observe("scroll", hover);
        observe("resize", hover);

        function suppress(event) {
            if (picked || !event.isTrusted || event.button !== 0) return;
            event.preventDefault();
            event.stopImmediatePropagation();
        }
        observe("pointerdown", suppress);
        observe("mousedown", suppress);
        observe("pointerup", suppress);
        observe("mouseup", suppress);
        observe("click", event => {
            if (picked || !event.isTrusted || event.button !== 0) return;
            suppress(event);
            const element = document.elementFromPoint(event.clientX, event.clientY);
            if (!element) return;
            const rect = element.getBoundingClientRect();
            const width = innerWidth;
            const height = innerHeight;
            const left = Math.max(0, rect.left);
            const top = Math.max(0, rect.top);
            const right = Math.min(width, rect.right);
            const bottom = Math.min(height, rect.bottom);
            if (right <= left || bottom <= top) return;

            const formField = element.closest("input,textarea,[contenteditable]");
            const selection = getSelection();
            const selectedText = !formField && selection && !selection.isCollapsed
                && element.contains(selection.anchorNode) && element.contains(selection.focusNode)
                ? selection.toString().slice(0, 500) : "";
            const path = selector(element);
            const target = {
                url: location.href,
                title: document.title.slice(0, 500),
                role: element.getAttribute("role") || element.localName,
                label: formField ? "" : (element.getAttribute("aria-label") || element.getAttribute("alt")
                    || (element.innerText || "").trim()).slice(0, 500),
                selector: path.length <= 500 ? path : "",
                contextNote: path.length > 500 ? "The element selector was too long to include." : "",
                selectedText,
                anchor: {x: event.screenX, y: event.screenY},
                click: {x: event.clientX / width, y: event.clientY / height},
                frame: {x: left / width, y: top / height, width: (right - left) / width,
                    height: (bottom - top) / height}
            };
            picked = element;
            hover();
            stop.show = () => {
                showPicked = true;
                overlay.style.background = "transparent";
                hover();
            };
            requestAnimationFrame(() => requestAnimationFrame(() => {
                browser.runtime.sendMessage({type: "anna-picked", id, target}).catch(console.error);
            }));
        });
        observe("keydown", event => {
            if (picked || event.key !== "Escape" || !event.isTrusted) return;
            event.preventDefault();
            event.stopImmediatePropagation();
            stop();
            browser.runtime.sendMessage({type: "anna-cancelled", id}).catch(console.error);
        });
        observe("pagehide", () => {
            stop();
            if (!picked) browser.runtime.sendMessage({type: "anna-cancelled", id}).catch(console.error);
        });
    }
})();
