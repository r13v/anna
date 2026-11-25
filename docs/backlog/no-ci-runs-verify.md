---
kind: idea
worth: yes
added: 2026-11-25
source: drive 20261125-0120-audit-fixes, f/audit @ f9ced6b
---

# No automatic run of the project checks

**Idea.** Run `mise run verify` automatically: in a pre-commit hook, in CI, or in both.

**Why it matters.** Today the checks run only when a person or an agent runs them by hand. A change that breaks SwiftLint, Biome or the tests can reach a commit without notice.

**Evidence.** The repository has no `.github/` directory and no Git hooks other than the samples. In the audit-fixes run, `swiftlint --strict` failed twice (line length, function body length), and only a manual `mise run verify` found it.

**Why it was deferred.** It is outside the audit fixes. Open question: CI needs a macOS runner with Xcode for `periphery` and the Swift checks. A pre-commit hook adds about 15 seconds to each commit.
