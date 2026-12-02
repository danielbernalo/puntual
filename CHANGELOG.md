# Changelog

Every release of Puntual, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org). No version has been released yet;
everything below is on `main`.

## [Unreleased]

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
- Signing rule: Puntual reads the current sign state first, signs once, and
  verifies the sign was registered, without retrying. A sign may still happen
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

### Fixed

- A sign request that times out or fails in transit is no longer treated as
  failed: Puntual reads the signs back, reports the sign as registered when it
  shows up, and otherwise marks it as unconfirmed. It is never sent again
  automatically.

[Unreleased]: https://github.com/danielbernalo/puntual/commits/main
