---
kind: idea
worth: later
added: 2026-11-25
source: drive 20261125-0120-audit-fixes, f/audit @ f9ced6b
---

# No scripted way to check Anna in the running app

**Idea.** Add a small script or project skill that drives a capture in the real app: press ⌃⇧A, click a target, type a comment, run Copy for Agent, and print `anna get` output.

**Why it matters.** The unit checks do not cover the comment panel, the event tap, or ScreenCaptureKit. An agent that checks these by hand spends many tool calls, and the result depends on timing.

**Evidence.** In the audit-fixes run, the runtime check took about 30 tool calls. Synthetic ⌃⇧A left Control pressed, so the next click opened a context menu. Typed text was lost twice because the script typed before the comment panel appeared; a later check with a 1.2 s wait after the click put the text in the panel 3 times out of 3. An `osascript` command for Google Chrome opened a macOS automation permission prompt.

**Why it was deferred.** It is outside the audit fixes. Accessibility permission for the shell is required.
