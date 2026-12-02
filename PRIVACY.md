# Anna Privacy Policy

Anna and the Anna Chrome extension operate **100% locally** on your device.

## Data collection

- Anna does **not** collect, transmit, store, or share any personal data, browsing history, page content, or screenshots with any remote server or third party.
- When you explicitly trigger element selection (`Ctrl+Shift+A` / `⌃⇧A` or the Anna menu), the extension captures the selected DOM element metadata and a screenshot of the active tab and sends it **only** to the local Anna desktop application on your own machine via Chrome Native Messaging (`com.r13v.anna.chrome`).
- Captured notes and screenshots are stored strictly in your local user application directory (`~/Library/Application Support/Anna` on macOS or `%LOCALAPPDATA%\Anna` on Windows) and are automatically pruned after 7 days.

## Permissions

- `nativeMessaging`: communicates exclusively with the locally installed Anna desktop app on your machine.
- `scripting` and `<all_urls>`: injects the element picker overlay into the active HTTP(S) tab only when you explicitly start element selection.
- `alarms`: keeps the local Native Messaging connection alive when needed.

## Contact

Questions or issues: https://github.com/r13v/anna/issues
