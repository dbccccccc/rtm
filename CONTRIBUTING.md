# Contributing

Bug reports are the most useful contribution right now, especially from real Windows machines:
the first versions were developed against Wine, which does not provide GPU counters, network
tracing or disk activity counters.

## Reporting a bug

Please include:

- your Windows version (`winver`), and whether rtm was running as administrator;
- the output of `rtm.exe --dump` (run it from a terminal; it prints one sample of everything rtm
  reads, and how long each source took);
- `%APPDATA%\RustTaskManager\crash.log` if it exists;
- what you did, what you expected, what happened.

## Building

```
cargo build --release
cargo test
cargo fmt --check
cargo clippy
```

Rust stable, Windows 10 or 11. Cross-compiling from Linux works with the
`x86_64-pc-windows-gnu` target and `mingw-w64`.

## Ground rules for changes

- **Efficiency first.** Nothing may block the window: system calls live in `src/sys/` and run on
  the sampler thread or a worker. Anything looked up per process must be cached. New data sources
  report their cost through the timings shown in Settings.
- **`unsafe` stays in `src/sys/`** (and `tray.rs`, `install.rs`, which are thin Win32 wrappers).
- **Say what the user needs to know.** Messages name what happened and what to do next; buttons
  say what they do.
- Keep `cargo fmt` and `cargo clippy` clean and add a unit test for any pure logic.
