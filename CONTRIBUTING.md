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

## Translations

Interface text is looked up by its English wording: `tr("End task")`, or
`trf("End {0}?", &[&name])` when a value goes into the sentence. Every such text has one line in
`src/i18n_table.rs` with a column per language.

- **Fixing a translation:** edit the line. Keep `{0}`, `{1}` placeholders (their order may
  change) and a trailing `…` where the English has one.
- **New text in the code:** wrap it in `tr` / `trf` and add its line to the table. `cargo test`
  lists anything that is missing.
- **A new language:** add a column to the table, a variant to `Language` and `Lang` in
  `src/i18n.rs` (name it in its own script, so people can find it), map the Windows language id
  in `system_language`, and pick the column in `tr`. If the script needs a font that is not
  already loaded, add it in `ui/theme.rs`.
- Prefer the terms Windows' own Task Manager uses in that language.
- Running with `RTM_I18N_LOG=<file>` writes every text that was shown untranslated to that file.

## Ground rules for changes

- **Efficiency first.** Nothing may block the window: system calls live in `src/sys/` and run on
  the sampler thread or a worker. Anything looked up per process must be cached. New data sources
  report their cost through the timings shown in Settings.
- **`unsafe` stays in `src/sys/`** (and `tray.rs`, `install.rs`, which are thin Win32 wrappers).
- **Say what the user needs to know.** Messages name what happened and what to do next; buttons
  say what they do.
- Keep `cargo fmt` and `cargo clippy` clean and add a unit test for any pure logic.
