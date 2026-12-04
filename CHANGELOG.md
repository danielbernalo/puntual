# Changelog

Every release of Puntual, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.1.1] - 2026-12-04

### Security

- The macOS app is signed with a Developer ID certificate and notarized by
  Apple, so it opens after dragging it from the dmg to Applications without
  the "damaged" or "cannot be opened" warnings (issue #25). Windows installers
  are not code-signed yet.

## [0.1.0] - 2026-12-03

### Added

- Project scaffold: a Tauri v2 desktop app for Linux, macOS and Windows, with a
  Rust core and a React, TypeScript, Tailwind CSS v4 and shadcn/ui interface,
  MIT-licensed, with CI that checks formatting, lints and tests on all three
  platforms.
- Day planner: signs are planned from the theoretical schedule Woffu defines
  for each day, with a small deterministic variation per sign. A worked block is
  never shorter than the theoretical one.
- Non-working days: weekends, holidays, vacations and absences from the Woffu
  calendar are skipped, including absences still pending approval. When the
  calendar cannot be read, or an absence cannot be identified, the day is
  treated as non-working.
- Signing rule: Puntual reads the current sign state first, signs once (the
  guarantee is kept by the persisted attempt ledger described under
  "Scheduler core", not by a single cycle), and verifies the sign was
  registered, without retrying. A sign may still happen
  automatically within a short catch-up window after its planned time (10
  minutes by default); once that window has passed, Puntual does not sign on
  its own and asks you instead.
- Missed-sign detection for today and the previous working day.
- Woffu client for the private web API, restricted to `https` `*.woffu.com`
  hosts, with redirects disabled and the session token kept out of error
  messages.
- Embedded Woffu login: the real Woffu login page opens inside Puntual, so email
  and password, Microsoft sign-in and multi-factor authentication all work, and
  the resulting session is stored in the operating system keychain and removed
  on logout.
- Scheduler core: each cycle signs today's next sign when it is due. Every
  sign attempt is saved to a persisted attempt ledger (as unconfirmed) before
  it is sent. That ledger, not any single cycle, is what guarantees a sign is
  never sent again automatically: unconfirmed, rejected and confirmed attempts
  all block automatic re-signing, across cycles and restarts. A sign that could
  not be confirmed (or an interrupted one) becomes a decision for you. If the
  attempt cannot be saved, nothing is sent. Manual and scheduled signs never
  run at the same time.
- Dry run, on by default: Puntual plans and notifies "Puntual ficharía ahora"
  once per planned sign and never sends a sign.
- Pending decisions for signs skipped while the computer was off or asleep,
  for unconfirmed signs, and for missing signs of today and the previous
  working day. Each is notified once, survives restarts, and can be signed now
  (today's signs only, in order) or ignored.
- An expired Woffu session is notified once until Puntual reads Woffu
  successfully again; network errors are reported without notifications.
- Pause automatic signing for today only.
- System tray: the icon shows the next sign (or why there is none: no session,
  paused, non-working day, connection problem), dry run and pending decisions,
  and its menu lets you sign now, pause or resume today, open Puntual or quit.
  Closing the window keeps Puntual running in the tray, and launching it again
  brings the open window to the front instead of starting a second copy.
- Puntual starts when you log in to your computer (on by default).
- Background scheduler: Puntual checks once a minute, on the minute, and right
  away after the computer wakes up or after you sign in or out. Missed signs are
  checked at startup, every hour and after waking up. Notifications are shown
  as desktop notifications. Settings and decisions are kept in `state.json` in
  Puntual's data directory.
- Settings and decisions are saved in a local file, written atomically and
  readable only by you on Linux and macOS. A file with unreadable content is
  set aside as `.bak` and Puntual starts fresh. Entries older than two weeks are
  removed.
- App window with tabs for Hoy, Calendario, Pendientes and Diagnóstico, plus
  Ajustes behind the gear icon. The interface is in Spanish and follows the
  system light or dark theme.
- Sign-in screen: without a session, Puntual explains what it does and opens the
  Woffu login, with a message for each login failure.
- Hoy: the state of the day, a dry-run badge, workday progress, and each planned
  sign with its theoretical time, planned time and status. It also shows
  warnings for pending decisions and buttons to sign now and to pause or resume
  today.
- Pendientes: one card per pending decision, with sign now and ignore.
- Pendientes: "Corregir en Woffu" opens your company's Woffu in the browser and
  shows what to add there (Presencia, the day, Modificar, the sign and its
  theoretical time); "Ya lo corregí" then closes the decision. Woffu's API
  cannot create a sign at a past time, so Puntual never writes past signs
  itself.
- Calendario: a month view of working days, holidays, vacations, absences and
  weekends from Woffu. Selecting a day shows its schedule and the signs
  registered for it. Woffu is only read.
- Ajustes: sign out, dry run (turning it off asks for confirmation because real
  signs will be sent), start with the system, sign breaks, the variation window
  for entry and exit, and the catch-up margin.
- Diagnóstico: a checklist of session, calendar, schedule, next sign, dry run,
  start with the system and notification permission, with a fix for each
  problem.
- Release workflow: pushing a `v<version>` tag builds installers for Linux
  (AppImage, deb, rpm), macOS (Apple silicon and Intel) and Windows (msi and
  setup.exe) and uploads them to a draft GitHub release. The build fails when
  the tag and the app version disagree. The installers are not code-signed
  yet; the README explains how to open them.

### Fixed

- A sign made with "Sign now" no longer takes the place of a planned sign
  (issue #21). Puntual now follows what Woffu shows instead of counting signs:
  it signs a planned exit only while you are inside, a planned entry only while
  you are outside (the day's first entry only when Woffu has no sign yet, and a
  return from a break only while Woffu's last sign is the break exit Puntual
  made), and the same rule decides which signs are reported as missing or can
  be signed from a pending decision. A sign Puntual made and Woffu shows is
  never asked about again after you sign by hand, and a day with no sign at
  all reports its missing entry the same day. Hoy shows "Trabajando" or "Fuera" and the worked time from your real
  Woffu signs against the day's schedule, lists those signs under "Fichajes en
  Woffu", and marks a planned sign Puntual did not need to make as "No hizo
  falta"; the diagnostics screen counts such a day as complete.

- A sign request that times out or fails in transit is no longer treated as
  failed: Puntual reads the signs back, reports the sign as registered when it
  shows up, and otherwise marks it as unconfirmed. It is never sent again
  automatically.
- "Sign now" always tells you when the sign could not be confirmed or the
  session has expired, even when Puntual had already told you about that sign
  or that session. Outside today's plan (for example on a non-working day) an
  unconfirmed sign now also becomes a pending decision.
- A Woffu login that is not finished within 15 minutes now reports a timeout
  instead of closing the window silently, and a keychain that cannot be read is
  reported as such instead of looking like you are signed out.
- A settings file that exists but cannot be read (for example while another
  program holds it open) is no longer replaced by a fresh one. Puntual runs on
  safe defaults (dry run) without saving anything until the next start, and
  leaves the start-at-login setting as it was. A file that is not valid text is
  now set aside as `.bak` like any other unreadable content.
- A sign is no longer sent when Puntual cannot save that it is about to send
  it (for example with a full disk): without that record a restart could send
  the same sign twice. Puntual tells you once and signs again as soon as it can
  save.
- When Woffu refuses a sign but still answers reads (for example when your
  company only allows signing from certain networks or devices), Puntual no
  longer reports an expired session and tries again every minute. The sign
  becomes a decision for you, notified once, and is not sent again on its own.
- A scheduled sign no longer goes out late when Puntual had to wait first
  (for a keychain prompt, or for another sign in progress): the time is read
  after the wait, so a sign whose catch-up window passed meanwhile becomes a
  decision instead.
- A keychain read that waits more than 30 seconds (for example on an unlock
  prompt nobody answers) no longer stalls Puntual: it counts as unavailable,
  no further prompts are opened while it waits, and you are notified once
  that Puntual cannot sign until the keychain can be read.
- When Woffu refuses a sign and also refuses the read that follows, Puntual now
  treats it as an expired session instead of a refused sign: it asks you once
  to sign in again, never sends that sign again on its own, and keeps it as a
  decision you can sign once you are back in. If the read that follows cannot
  tell what happened, the sign is still reported as refused, and if it shows the
  sign was registered anyway, it counts as signed.
- "Sign now" while Puntual is checking your signs now says "Puntual está
  comprobando tus fichajes, inténtalo en unos segundos" (in the tray and in the
  app) instead of a generic message. Nothing is sent in that case.

### Security

- Releases include a `SHA256SUMS` file and a build-provenance attestation for
  every installer, so a download can be checked before opening an unsigned
  build (see "Verify a download" in the README).
- Installers are built without any write access to the repository. Only a
  final job that runs no project code uploads them to the draft release.
- The app window can no longer open URLs. "Corregir en Woffu" asks the Rust
  side, which opens only the company Woffu address of the stored session.

[Unreleased]: https://github.com/danielbernalo/puntual/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/danielbernalo/puntual/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/danielbernalo/puntual/releases/tag/v0.1.0
