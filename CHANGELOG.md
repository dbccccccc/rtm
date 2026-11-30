# Changelog

## 0.2.0

Added
- Live meter in the notification area: one icon with bars for CPU, memory, GPU and disk, or one
  history graph per resource. Tooltip with the numbers, menu with Open / Performance /
  Run new task / Start with Windows / Exit.
- Runs in the background: closing the window keeps the meter (optional), `--tray` starts hidden,
  "Start with Windows" for the current user. Starting the program again, or pressing
  Ctrl+Shift+Esc once it is the Task Manager, reopens the running instance instantly.
- Built-in setup: `rtm --install` copies the program to Program Files, adds a Start menu shortcut
  and an "Installed apps" entry, and registers it in place of Windows Task Manager.
  `rtm --uninstall` reverses all of it. Both are also buttons in Settings.
- Welcome card on first run, keyboard shortcuts (F1 lists them), Ctrl+1..7 to switch pages,
  Ctrl+N, Ctrl+Q.
- Hover a process name to see what it is: publisher, location, owner, start time, command line.
- Ending a Windows system process always asks first, with a plain warning.
- Chinese, Japanese and Korean names are drawn correctly; the font is loaded only when needed.
- "Nothing matches" state with a Clear filter button.
- `crash.log` plus a message box when the program hits an internal error.

Changed
- No frames are drawn while the window is hidden or minimized, and its memory is handed back to
  Windows when it is closed to the tray.
- A second instance can no longer hang on a frozen first instance.

## 0.1.0

- First version: Processes, Performance, App history, Startup apps, Users, Details, Services,
  Settings, Run new task, replacing Task Manager from Settings.
