# Puntual

Desktop app (Linux, macOS, Windows) that clocks you in and out of **Woffu** at the
theoretical schedule your company defines, with a few minutes of natural variation.
It skips weekends, holidays, vacations and absences from your Woffu calendar, and
notifies you when today's or the previous working day's sign is missing.

> **Status:** early development. Dry run is on by default: signing against a live
> Woffu account has not been verified yet.

## Screenshots

The Hoy view on each system:

| Linux | Windows | macOS |
|:---:|:---:|:---:|
| <img src="docs/screenshots/linux.png" alt="Puntual on Linux" width="260"> | <img src="docs/screenshots/windows.png" alt="Puntual on Windows" width="260"> | <img src="docs/screenshots/macos.png" alt="Puntual on macOS" width="260"> |

## Disclaimer

- Puntual is **unofficial** and **not affiliated with Woffu**. It uses Woffu's private
  web API, which can change at any time and whose use may conflict with Woffu's terms.
- In Spain, working-time records (Real Decreto-ley 8/2019) must reflect the hours you
  actually work. **You are responsible for signing only hours you really work.** Puntual
  is an assistant that saves you from forgetting to sign; it is not a replacement for
  working those hours.
- Use it at your own risk. See the [LICENSE](LICENSE).

## How it works

1. Reads your **theoretical schedule** from Woffu (for example `08:00–14:00` and
   `15:00–17:00`).
2. Reads your **calendar**: weekends, holidays, approved vacations and absences are
   non-working days. If the calendar can't be read, the day is treated as non-working.
3. Plans each IN/OUT with a small deterministic offset (by default IN 6 minutes early to
   1 late, OUT up to 8 late). A worked block is never shorter than the theoretical one.
4. Signs at the planned time. Woffu signs are a toggle, so Puntual always reads the current
   state first, posts once, and verifies the sign was registered.
5. If your computer was off or asleep at the planned time, Puntual **does not sign a past
   time on its own**: it notifies you and lets you decide. The same goes for a sign it sent
   but could not confirm: it is never sent again automatically.
6. Runs in the background from the system tray and starts when you log in. The tray shows
   the next sign and lets you sign now, pause today or open Puntual; closing the window
   keeps Puntual running in the tray.
7. Starts in **dry run**: it notifies "Puntual ficharía ahora" at each planned sign and
   sends nothing to Woffu until you turn dry run off.

## Architecture

Tauri v2 app with a hexagonal Rust core and a React UI.

```
src-tauri/src/
  domain/        pure rules: schedule, day status, planner, decisions (unit tested)
  application/   use cases (sync calendar, plan day, sign, detect missed signs)
  ports/         traits for the time-tracking provider, notifier, credentials, clock
  adapters/      Woffu HTTP client, OS keychain, SQLite log, Tauri notifications
src/             React + TypeScript + Tailwind CSS v4 + shadcn/ui
```

## Install

Installers are attached to each [GitHub release](https://github.com/danielbernalo/puntual/releases):

| System | File |
|---|---|
| Linux | `.AppImage` (any distribution), `.deb` (Debian, Ubuntu), `.rpm` (Fedora, openSUSE) |
| macOS | `.dmg`: `aarch64` for Apple silicon, `x64` for Intel |
| Windows | `.msi` or `-setup.exe` |

- **macOS**: the app is signed and notarized by Apple. Drag it to Applications
  and open it; macOS only asks once to confirm opening an app downloaded from
  the internet. Releases up to 0.1.0 were not signed: if one says it "is
  damaged", run `xattr -dr com.apple.quarantine /Applications/Puntual.app`.
- **Windows**: the installers are **not code-signed yet**. SmartScreen shows
  "Windows protected your PC". Choose
  **More info** → **Run anyway**.
- **Linux**: make the AppImage executable (`chmod +x Puntual_*.AppImage`). The tray
  icon needs AppIndicator support; on GNOME install the
  [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/).

Puntual starts in **dry run**: it shows what it would sign but sends nothing
until you turn dry run off in Ajustes.

### Verify a download

Each release has a `SHA256SUMS` file and a signed build-provenance attestation
for every installer, made by GitHub Actions from the tagged commit:

```sh
sha256sum -c SHA256SUMS --ignore-missing         # Linux
shasum -a 256 -c SHA256SUMS --ignore-missing     # macOS
gh attestation verify <installer-file> --repo danielbernalo/puntual   # any OS
```

On Windows, run `Get-FileHash <installer-file>` (for the `.msi` or the
`setup.exe`) and compare the hash with its line in `SHA256SUMS`; PowerShell
prints it in uppercase, so ignore the case. Or run the same
`gh attestation verify` command.
`gh attestation verify` needs the [GitHub CLI](https://cli.github.com) signed in
(`gh auth login`).

## Development

Toolchain versions are pinned in [`mise.toml`](mise.toml) (Rust stable, Node 24, pnpm 11).

```sh
mise install
pnpm install
pnpm tauri dev        # run the app
pnpm test             # frontend tests (Vitest)
cd src-tauri && cargo test && cargo clippy --all-targets -- -D warnings
```

Linux also needs the Tauri system libraries (`webkit2gtk-4.1`, `libayatana-appindicator3`,
`librsvg2`). See the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

## Contributing

Bug reports, proposals and pull requests are welcome. Open an issue before any
non-trivial change, and never paste Woffu tokens or personal data in public.

- [Contributing guide](CONTRIBUTING.md): the issue → branch → pull request flow,
  checks, architecture and privacy rules.
- [Code of Conduct](CODE_OF_CONDUCT.md)
- [Security policy](SECURITY.md): report vulnerabilities privately.
- [Changelog](CHANGELOG.md)

## Credits

The Woffu API knowledge and several design ideas (deterministic jitter, verify-after-sign,
the doctor checklist) come from these MIT-licensed projects:
[woffux](https://github.com/ngavilan-dogfy/woffux),
[toffu](https://github.com/Madh93/toffu),
[woffu-client](https://github.com/ProtossGP32/woffu-client),
[mcp-woffu-server](https://github.com/iflorit/mcp-woffu-server) and
[woffu-mcp](https://github.com/devidbarreiro/woffu-mcp).

## Support

Puntual is free and open source. If it is useful to you, you can support its development:

[![Buy me a coffee](https://img.shields.io/badge/Buy%20me%20a%20coffee-FFDD00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/hletuXGJmn)

## License

[MIT](LICENSE)
