# puntual — desktop auto clock-in/out for Woffu

Objective: open-source Tauri v2 desktop app (Linux/macOS/Windows) that signs Woffu IN/OUT at the company's theoretical schedule ± jitter, skips non-working days, and notifies missing signs.
Branch: `main` (new repo, initial scaffold) then `feat/*`. Delivery: ask-on-risk. Runners: `cargo test` (Rust core), `pnpm vitest` (UI).
Plan: `~/.claude/plans/vamos-a-crear-un-agile-creek-of-3f727523-2cf0-405c-acec-8ac07e8cc9c1.md`.

## Specs

- S1: "crear una app que sea capaz de trackear en hora la entrada y salida del usuario" — sign IN/OUT automatically in Woffu.
- S2: "segun su calendario si tiene algun dia feriado, o si esta de vacaciones no debera hacer trackers" — skip weekends, holidays, vacations, absences from the Woffu calendar. Missing calendar data ⇒ not working (assumption: safe default).
- S3: "quiero que sea una app de escritorio, para linux, mac, windows" — Tauri v2, Rust core + React/TS UI.
- S4: "notifique si no ha podido hacer la entrada o salida del dia en curso, o el anterior" — OS notification for missing signs today and previous working day.
- S5: "el horario teorico que pone el centro ese horario es el que debemos marcar, con unos +- minutos de diferencia" — plan signs from Woffu's theoretical schedule (e.g. 08:00–14:00, 15:00–17:00) with deterministic jitter; worked block never shorter than planned.
- S6: Catch-up decision (user choice "Notificar y preguntar"): if the PC was off/asleep at the scheduled time, never sign a past time blindly; create a pending decision (sign now / register theoretical / ignore) + notification.
- S7: UI = tray popover style "A", palette "Azul Woffu familiar" (#2563EB accent, #4CAF7D progress), Tailwind v4 + shadcn/ui ("shadcn/ui + Tailwind v4").
- S8: "repositorio publico open source" — MIT license, README with unofficial/legal disclaimer. Public repo creation and push only after explicit user confirmation.
- S9: Auth (user, verbatim): "tienes que abrir una url, que redireccione y asi crea la cookie o token o l oqu sea necesario, mucha gente inicia con microsoft oauth otros con usuario contraena, que dices de abrir un localhost:puerto con el login?" — decision: localhost OAuth callback is not possible (Puntual is not a registered OAuth client; cookie domain mismatch). Instead an in-app Tauri webview opens the real Woffu login (password, Microsoft OAuth, MFA) and Puntual reads the `woffu.token` cookie via `WebviewWindow::cookies()`; re-open on expiry. Replaces the password flow from the plan.
- S10: Signs per day (user choice "Configurable, por defecto 2"): default signs only the day entry (first slot start) and exit (last slot end) — Woffu auto-fills scheduled breaks (signType=2); setting "Fichar pausas" (`sign_breaks`) signs every slot. Count only real signs (signType=0), ignoring template placeholders (signType=1) and auto-filled breaks (signType=2).

## Tasks

| ID | Specs | Route | Status | Evidence |
|---|---|---|---|---|
| T0 | S1,S2,S5,S9 | inline | done: user ran spike; findings L11; fixtures 4b7dfe9 | commits a23ba81, 4442995 |
| T1 | S3,S8 | inline | done, commit 78b6588 | pnpm test 1 passed; pnpm build ok; cargo fmt/clippy clean |
| T2a | S2,S4,S5,S6 | inline (TDD) | done, commit 50256c4 (assess: medium, under_budget) | RED 23 failed → GREEN 23 passed |
| T2b | S1,S4,S6 | inline (TDD) | done, commit 2adc6d2 | RED 12 failed → GREEN 35 passed; clippy clean |
| T3 | S1,S2,S5,S10 | delegated (writer trigger: parallel unit with T3b, disjoint surfaces, worktree) | done, commits 6728905 + 7e7c6f2 | RED 16 failed → GREEN 17 client tests; review lenses: 0 confirmed |
| T3b | S9 | delegated (writer trigger: parallel unit with T3; Risk: item 2 credentials) | done, commits c3e8247 + 2bff0e1 + 7e7c6f2; native review approved + acknowledged (lineage review-3ff691b2e4a012cf, authority burned) | RED 17 failed → GREEN; 1 medium confirmed+fixed (Windows keychain size) |
| T4 | S4,S6 | pending — must handle review advisories: sign POST timeout is ambiguous (re-read signs before any retry/decision), login timeout emits no event, session_status swallows keychain errors, calendar has no upper bound | — |
| T5 | S7 | inline | pending | — |
| T6 | S3 | inline | pending | — |
| T7 | S6 | inline | pending (experimental) | — |

T0 spike CLI · T1 scaffold/CI/license/README · T2 domain+application · T3 Woffu adapter · T4 scheduler/tray/notifications · T5 UI screens · T6 release workflow · T7 retroactive sign.

## Log

- L1 (2026-12-02, user, verbatim): "vamos a crear un repositorio publico open source, la idea es crear una app que sea capaz de trackear en hora la entrada y salida del usuario, tambien es importante tener en cuenta que segun su calendario si tiene algun dia feriado, o si esta de vacaciones no debera hacer trackers, puedes revisar la pagina se llama woffu https://woffu.com/es/ y busca en github colaboraciones parecidas a personas con woffu y copiate lo que sirva , e implementamos la nuestra asi como te dije, te paso captura de la [Image #1] [Image #2] quiero que sea una app de escritorio, para linux, mac, windows, notifique si no ha podido hacer la entrada o salida del dia en curso, o el anterior, fijate que en las imagenes tenemos el horario teorico que pone el centro ese horario es el que debemos marcar, con unos +- minutos de diferencia. hazte un plan, explicame la arquitectura, lenguaje, y todo lo demas"
- L2 (2026-12-02, user, verbatim): "pasame tambien el diseno de las pantallas, que vaya a tener pasame 3 tipos y decidimos color" → chose A (tray popover) + "Azul Woffu familiar".
- L3 (2026-12-02, user, verbatim): "puedes utilizar gluestack-ui con tailwincss no" → verified gluestack is React Native-first (NativeWind + react-native-web, Next.js/Expo only); user chose "shadcn/ui + Tailwind v4".
- L4: Plan approved. Repo created at `~/Datos/workspaces/github/puntual` (git init, branch main). Rust toolchain absent on host; pinning rust/node/pnpm via project `mise.toml`.
- L5 (2026-12-02, user): app/repo name "Puntual" (binary/crate `puntual`); avoids the Woffu trademark. Directory renamed from working name fichador.
- L6 (2026-12-02): T1 scaffold done — create-tauri-app react-ts, Tailwind v4 + shadcn/ui (radix-nova preset, brand tokens, system font), Vitest, MIT LICENSE, README with disclaimer and MIT credits, CI (fmt/clippy/test on 3 OS + frontend). Toolchain pinned in mise.toml.
- L7 (2026-12-02): T2a domain via TDD — RED: 23 failed (todo!), GREEN: 23 passed. Decisions: vacation detected by absence name ("vacacion"/"vacation"); contiguous slots merged; jitter at second granularity, triangular distribution, splitmix64 over seed+date; signs_done count drives next action (Woffu toggle). Next: T2b ports + application, then T0 spike needs user's Woffu credentials.
- L8 (2026-12-02, user): commit identity "Daniel Bernal <danielbernal@nuevoeste.com>" (repo-local config). Engram mirror pending: mem_save returned ambiguous_project (session rooted at parent dir).
- L9 (2026-12-02): T2b — TimeTrackingProvider port (async, toggle sign), tick() use case (non-working skip, wait, sign+verify without POST retry, NeedsDecision past catch-up), detect_missed() for today + previous working day (10-day lookback). Next: T0 spike (needs credentials) → T3 adapter; T4/T5 can proceed in parallel.
- L10 (2026-12-02): S9 added (webview login). T0 spike example written: GET-only dump of users, workday, schedules, workday slots (today/yesterday), workdaylite, calendar-events, signs, signs/slots, diaries/presence; redacts personal keys; output woffu-dump/ (git-ignored). reqwest/base64 are dev-deps until T3.
- L11 (2026-12-02): T0 spike run by user. Findings: `/api/svc/core/users/{id}/diarysummaries/workday/slots?date=` gives per-date schedule (startTime,endTime1,startTime2,endTime2..4) and signSlots (signType 0 real, 1 placeholder, 2 auto-filled break); `workday.timeSpans` = today split shift; calendar-events Schedule.TimeSlots is merged 08-17 (unusable for breaks); `/schedules` 404; absences use resource keys (`_VacationTypeVacation`, `_VacationTypeOthers`) and AbsencePendingEvents exist; half-day absences exist (AbsenceFractionDay 0.5). Security: users.json carried SecretKey/NIN/Acronym/UserNumber unredacted locally (never printed); local dump re-redacted and spike list widened; short keys now match exactly (the `nin` suffix had redacted `signIn`).
- L12 (2026-12-02): S10 implemented via TDD (RED 3 → GREEN 38): `DaySchedule::without_breaks`, `PlanSettings.sign_breaks` (default false), `effective_schedule`.
- L13 (2026-12-02): user enabled ultracode. Shared base committed 4b7dfe9 (WoffuToken JWT parsing TDD RED 4 → GREEN 42; anonymized fixtures; deps reqwest/base64/keyring/wiremock; module stubs with owners). Launched workflow wf_a7d4263f-de0: writers adapter (T3) + login (T3b) in isolated worktrees → 2 review lenses each → refute medium/high → one fix batch. Decision: pending absences count as non-working.
- L14 (2026-12-02): workflow wf_a7d4263f-de0 done (9 agents). Adapter: 17 wiremock tests, https *.woffu.com allowlist, no redirects, no retry, token/userId never in errors; 0 confirmed findings. Login: pick_session_token, company_host, login_completion, keychain store (keyring v4 set_secret bytes), commands open_woffu_login/session_status/logout, events session-changed/login-failed; 1 medium confirmed + fixed. Parent: cherry-picked onto main (surfaces checked), seam check 79 passed; fixed lows inline (unnamed absence fails closed, async session_status; RED 1 → GREEN 80), wired commands (7e7c6f2). Risk: item 2 (credentials). Native assess with --escalate-item 2 → high, review_due; user granted consent; lenses risk/resilience/reliability.
- Open (needs live check): real Microsoft OAuth login on 3 OS, sign POST body + timezoneOffset against Woffu, cookie store sharing for logout.
- L15 (2026-12-02): native review (risk, resilience, reliability) approved; 0 blocking; 7 advisory → T4 follow-ups (R4-sign-timeout-ambiguous-outcome, R4/R3-login-timeout-emits-no-event, R3/R4-session-status-swallows-store-errors, R3-calendar-no-upper-bound, R3-non-utf8-test-weak). Acknowledged; boundary advances to 7e7c6f2. Note: zsh lacks mapfile — run capture loops under bash.
