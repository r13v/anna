# Windows Named Pipe DACL and full interactive VM e2e

## Why

1. `crates/anna-win/src/chrome_bridge.rs` uses `PIPE_REJECT_REMOTE_CLIENTS` and `FILE_FLAG_FIRST_PIPE_INSTANCE`, but passes default security attributes (`None`) to `CreateNamedPipeW`. An explicit current-user-only DACL would match the `0o700` socket directory guarantee on macOS.
2. `scripts/vm/win-verify.ps1` verified `anna.exe --help`, the Windows 11 `Review` window (`ComCtl32 v6`), and single-instance behavior on `prichal-win`, but launching a second target app (`winver.exe`) hit `cua-driver`'s 15s launch helper timeout under ARM64 x64-emulation.
3. `mise.vm.toml` can also run `cargo xwin clippy --target x86_64-pc-windows-msvc` to lint Windows-only Win32 code.
