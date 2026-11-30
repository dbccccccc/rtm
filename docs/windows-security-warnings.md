# When Windows says the app is dangerous

Rust Task Manager is not code-signed yet. Windows warns about every program without a known
signature, whatever the program does, so a warning here means "Windows does not know who made
this", not "Windows found something bad". This page says what each warning means, how to check
your download, and what the project is doing about it.

## Which warning did you get?

| What you see | Who is speaking | What you can do |
|---|---|---|
| Blue box, **Windows protected your PC** | SmartScreen: unknown publisher, file has no reputation yet | **More info → Run anyway**, or right-click `rtm.exe` → Properties → **Unblock** |
| Browser: **rtm.exe isn't commonly downloaded** | The same check, at download time | **… → Keep → Keep anyway** |
| Yellow permission prompt, **Unknown publisher** | User Account Control, when installing or restarting as administrator | Expected for an unsigned program; answer Yes if you started it |
| **Smart App Control blocked an app** (Windows 11) | Smart App Control blocks unsigned programs outright | There is no per-app exception. Use a signed release once there is one |
| Windows Security: **Threat found**, with a name such as `Trojan:Win32/...` | Antivirus detection | Do not override it. Check your download (below) and open an issue with the threat name |

Please do not switch Microsoft Defender off or exclude whole folders for this program.

## Check your download

Each release comes with `SHA256SUMS.txt`. In PowerShell, in the folder with the download:

```
Get-FileHash rtm.exe -Algorithm SHA256
```

The value must match the one in `SHA256SUMS.txt`. Releases built by this repository's workflow
also carry a build attestation, which proves the file was built by GitHub from a specific
commit:

```
gh attestation verify rtm.exe --repo OWNER/REPO
```

Or skip the download and build it yourself: `cargo build --release` (see the README).

## Why a task manager looks suspicious to security software

It has to do things that malware also does, so it helps to say them out loud. Everything below
is in the source code.

- It lists every process and can end, suspend or lower the priority of a process, and write a
  memory dump of one, when you ask it to.
- Started as administrator, it turns on the debug privilege (to see system processes) and reads
  Windows' network event trace (for per-process network use).
- **Only if you choose to install:** it copies itself to `C:\Program Files\Rust Task Manager`,
  adds a Start menu shortcut and an *Installed apps* entry, and sets one registry value,
  `Image File Execution Options\taskmgr.exe\Debugger`, so that Ctrl+Shift+Esc starts it. This is
  the same mechanism Sysinternals Process Explorer uses for "Replace Task Manager".
  `taskmgr.exe` itself is never touched. Uninstalling removes all of it.
  Changing that one value from a window without administrator rights starts the same program
  once more with `--taskmgr=use` or `--taskmgr=restore`, after Windows has asked for permission.
- **Only if you switch it on:** one `Run` value for your user account ("Start with Windows").

It does not connect to the internet, does not update itself, installs no driver or service, and
sends no data anywhere. "Search online" opens your browser.

## For maintainers: making the warnings go away

Two things help, and only the first is in your hands.

1. **Sign every release.** `.github/workflows/release.yml` signs `rtm.exe` when signing is
   configured (the variables are listed at the top of that file). Options:
   - [Azure Artifact Signing](https://azure.microsoft.com/products/artifact-signing) (formerly
     Trusted Signing), a paid Microsoft service that validates your identity and signs from CI.
     Check on that page that it is offered for your country and account type.
   - [SignPath Foundation](https://signpath.org/), free signing for open-source projects that
     meet its conditions. The certificate names SignPath Foundation as the publisher.

   A signature replaces "Unknown publisher" with a name, and a trusted signature is what Smart App
   Control looks for.
2. **Reputation.** SmartScreen may keep warning about a newly signed program until enough people
   have run it. With a signature the reputation stays with the certificate from release to
   release; without one every new version starts from zero. Microsoft's explanation:
   <https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation>

If Microsoft Defender Antivirus detects a release as malware, submit the file as a software
developer at <https://www.microsoft.com/wdsi/filesubmission> and say that it is a false
positive. Official releases are built by the workflow with the standard MSVC toolchain.
