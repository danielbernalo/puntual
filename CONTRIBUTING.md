# Contributing

Thanks for looking. Puntual is in early development, so a clear bug report or a
well-argued proposal is as valuable right now as code.

Puntual talks to Woffu with your real session and signs your real working time.
That shapes most of the rules below: keep personal data out of public places,
and talk about a change before you build it.

## Before you start

- Read the [Disclaimer](README.md#disclaimer). Puntual is unofficial, uses
  Woffu's private web API, and exists to save you from **forgetting** to sign,
  not to sign hours you did not work (Spain's Real Decreto-ley 8/2019 requires
  the record to reflect your real hours). Proposals that work against that,
  such as signing on behalf of someone else or inventing worked time, will be
  closed.
- Read the [Privacy](#privacy) section. It is short, and it is the one rule that
  is not negotiable.
- By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).
- Security problems do **not** go in a public issue. See [SECURITY.md](SECURITY.md).

## Reporting a bug

Open a [bug report](../../issues/new?template=bug_report.yml). The form asks for
your operating system, the Puntual version or commit, and how you log in to
Woffu (email and password or Microsoft sign-in), because those three decide
most of the code paths a sign goes through.

Logs help, but read them before pasting. Remove anything that matches the
[Privacy](#privacy) list; the form will ask you to confirm you did.

## Proposing a change

Open a [proposal](../../issues/new?template=feature_request.yml). The form leads
with the problem rather than the solution on purpose: a clearly stated problem
often has a better answer than the one either of us walked in with.

## The flow: issue, branch, pull request, review, merge

1. **Issue first** for anything that is not trivial. A typo or a broken link
   can go straight to a pull request; a behaviour change, a new Woffu endpoint
   or a new dependency should be agreed in an issue first. Ten minutes in an
   issue can save an afternoon in a branch. Wait for the `status:approved`
   label before you invest real time.
2. **Branch** from `main`:

   ```sh
   git switch -c fix/short-description main
   ```

   Branch names are `type/description`, with `type` one of `feat`, `fix`,
   `chore`, `docs`, `refactor`, `perf`, `test`, `build`, `ci` or `revert`,
   lowercase, words separated by hyphens.

3. **Commit** using [Conventional Commits](https://www.conventionalcommits.org),
   with a scope when one fits:

   ```text
   feat(planner): plan breaks when sign_breaks is enabled
   fix(woffu): fail closed on unnamed absences
   docs: explain the fixture anonymization rules
   ```

   One commit per unit of work: something a reviewer can understand, and you
   can revert, on its own. Tests and docs go in the same commit as the
   behaviour they cover, not in a commit per file type.

4. **Open a pull request** against `main`. Fill in the template, link the issue
   with `Closes #<number>`, and say which `type:*` label fits (maintainers apply
   labels; contributors from forks cannot). Keep it small:
   one concern per pull request. If a change grows past a few hundred lines,
   split it into a chain of pull requests that each stand on their own.
5. **Review.** CI must be green on every platform. A maintainer reviews, and
   pushing new commits after a review asks for a fresh look.
6. **Merge.** `main` is protected: changes land only through pull requests with
   green CI on all platforms, the branch must be up to date with `main`, every
   review conversation must be resolved, and history stays linear, so pull requests are merged by squash or
   rebase, never with a merge commit. Rebase on `main` instead of merging
   `main` into your branch.

### Labels

- `type:*` says what kind of change it is: `type:bug`, `type:feature`,
  `type:docs`, `type:refactor`, `type:chore`, `type:breaking-change`. Every
  pull request ends up with exactly one; a maintainer applies it.
- `status:*` tracks triage: new issues start as `status:needs-triage`, become
  `status:approved` once agreed, or `status:blocked` while they wait on
  something else.
- `area:*` says where it lives: `area:woffu-api`, `area:login`, `area:core`,
  `area:ui`. `platform:linux`, `platform:macos` and `platform:windows` mark
  problems specific to one system.
- `good first issue` and `help wanted` are good places to start.

## Development setup

Toolchain versions are pinned in [`mise.toml`](mise.toml): Rust stable (with
`clippy` and `rustfmt`), Node 24 and pnpm 11.

```sh
mise install          # install the pinned toolchain
pnpm install          # install frontend dependencies
pnpm tauri dev        # run the app
```

On Linux, Tauri also needs these system libraries. On Debian and Ubuntu (the
same packages CI installs):

```sh
sudo apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
```

For other distributions, macOS and Windows, see the
[Tauri prerequisites](https://tauri.app/start/prerequisites/).

## Tests and checks

Run exactly what CI runs before you open a pull request. Any failure here fails
the pull request.

Rust core, from `src-tauri/`. Tauri needs the frontend output directory
(`frontendDist`, `../dist`) to exist at compile time, and `dist/` is git-ignored,
so create a placeholder first as CI does (or run `pnpm build` before these):

```sh
cd src-tauri
mkdir -p ../dist
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Frontend, from the repository root:

```sh
pnpm install --frozen-lockfile
pnpm test             # Vitest
pnpm build            # tsc + vite build
```

CI runs the Rust job on Linux, macOS and Windows. If you can only test on one
of them, say which in the pull request.

Behaviour changes come with tests. Write the failing test first when you can,
then make it pass. Tests that talk to Woffu use recorded fixtures and a local
mock server, never the real service.

## Architecture

Puntual is a Tauri v2 app with a hexagonal Rust core and a React UI.

```text
src-tauri/src/
  domain/        pure rules: schedule, day status, planner, decisions
  application/   use cases: sign tick, missed-sign detection
  ports/         traits the core depends on: time-tracking provider, credential store
  adapters/      Woffu HTTP client, OS keychain
  login.rs       embedded Woffu login window and session commands
src/             React + TypeScript + Tailwind CSS v4 + shadcn/ui
```

Rules that keep it that way:

- **Dependencies point inward.** `domain` depends on nothing else in the crate.
  `application` depends on `domain` and `ports`. Only `adapters` know about
  HTTP and the keychain; Tauri glue (commands, windows, events) lives at the
  edge, in `login.rs` and `lib.rs`, and never inside `domain` or `application`.
- **New I/O means a new port.** If a use case needs something from the outside
  world, add a trait to `ports/` and implement it in `adapters/`. Use cases are
  tested against fakes, not against real adapters.
- **The UI follows the container/presentational split.** Containers fetch data
  and call Tauri commands; presentational components receive props and render.
  Reuse the shadcn/ui components in `src/components/ui/` before writing new
  ones.
- **Woffu signs are a toggle.** Any code that signs must read the current state
  first, post once, and verify. Never retry a sign request blindly: a timeout
  does not mean the sign was not registered.

## Privacy

Puntual handles a Woffu session that can sign on your behalf, and Woffu
responses contain personal and company data. **Never paste any of the
following** in an issue, pull request, commit, test fixture, log or screenshot:

- the `woffu.token` cookie, any other cookie, or an `Authorization` header;
- anything from a `woffu-dump/` directory (the output of the read-only spike in
  `src-tauri/examples/woffu_dump.rs`; it is git-ignored for this reason);
- employee ids, user ids, company ids, names, email addresses, national id
  numbers or phone numbers;
- your company's name or its `<company>.woffu.com` host;
- raw Woffu API responses that have not been anonymized.

If you are unsure whether something is personal, leave it out and describe it
instead. If you already posted something sensitive, edit it out, and if it was a
session token, treat it as compromised and end that Woffu session as soon as
you can.

### Test fixtures

Tests read Woffu responses from `src-tauri/tests/fixtures/woffu/`. Every
fixture there is anonymized:

- ids are replaced with obvious placeholders (`1000001`,
  `00000000-0000-4000-8000-000000000003`);
- names and company names are replaced with fictional ones (`ACME HQ`,
  `ACME SPAIN`); tests that need a company host use `acme.woffu.com`;
- personal fields are removed or nulled, keeping only the shape and the values
  the code under test reads.

Fixtures recorded from real responses live at the top level, named after the
endpoint and date they represent. Hand-written shapes that Woffu can return but
that were not observed in a real account live in `synthetic/`. When you add a
fixture, anonymize it first, and check the diff line by line before
committing.

## Changelog and releases

[CHANGELOG.md](CHANGELOG.md) follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A pull request that
changes behaviour adds a line under `## [Unreleased]`, in the right section
(`Added`, `Changed`, `Fixed`, `Removed`, `Security`), written for someone who
uses Puntual rather than for someone who reads the code, with a link to the
pull request.

### Cutting a release

Releases are built by [`.github/workflows/release.yml`](.github/workflows/release.yml)
and published by a maintainer:

1. On `main`, move the `Unreleased` entries of the changelog under a new
   `## [<version>] - <date>` heading.
2. Set the same version in `package.json`, `src-tauri/Cargo.toml` and
   `src-tauri/tauri.conf.json`, and check it with
   `node scripts/check-version.mjs`. Merge that through a pull request.
3. Tag the merge commit and push the tag:
   `git tag v<version> && git push origin v<version>`.
4. The workflow checks that the tag matches the version and that its release
   is not published yet, then builds Linux,
   macOS (Apple silicon and Intel) and Windows installers without any write
   token. `scripts/collect-release-assets.mjs` checks that every installer is
   there and writes `SHA256SUMS`. A last job, which runs no project code,
   creates or reuses the **draft** release, attests the build provenance of
   every file and uploads them.
5. Wait until the whole workflow run has finished: the draft appears before its
   files are uploaded, and a published release can no longer get files.
6. Download and try at least one installer, check it with
   `gh attestation verify <file> --repo danielbernalo/puntual`, then publish the
   draft on GitHub.

Only repository admins can create, move or delete `v*` tags (a tag ruleset
enforces it), so a release always starts from an admin's tag.

Releases are immutable once published (a repository setting): their files and
tag can no longer change, and the tag name cannot be used again even if the
release is deleted. Check the draft before publishing; to fix a published
release, bump the version and tag again.

If a build or the "Release assets" job of a tag run fails, use "Re-run failed
jobs" (or "Re-run all jobs"): nothing has been uploaded to the release yet.

If only the last job, `release` (shown as "Draft release"), fails, for example
during a GitHub API outage, use "Re-run failed jobs". It reuses the installers
already built and checksummed by that run, which are kept for as long as
`retention-days` on the `release-assets` upload in
`.github/workflows/release.yml` says. "Re-run all jobs" would rebuild
every platform instead. Once those files have expired, delete the draft and
push a new patch version. If the job reports more than one draft for the tag,
delete the extra drafts on GitHub and re-run it.

Pull requests that change the release setup build the same installers as
workflow artifacts without creating a release. Those builds are not
code-signed.

### macOS signing

Tag runs sign the macOS app with a Developer ID Application certificate and
notarize it with Apple, then check the app inside each dmg with `codesign`,
`stapler` and `spctl`. The secrets live in the `macos-signing` environment,
which only accepts `v*` tags, so pull request runs never see them. A tag run
fails if one is missing:

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | The Developer ID Application certificate and its private key as a `.p12`, base64 on one line |
| `APPLE_CERTIFICATE_PASSWORD` | The `.p12` export password |
| `APPLE_API_KEY` | Key ID of an App Store Connect team API key with Developer access |
| `APPLE_API_ISSUER` | Issuer ID shown above that keys table |
| `APPLE_API_KEY_P8` | Contents of the downloaded `AuthKey_<key id>.p8` file |

Set them with `gh secret set <name> --env macos-signing`. The certificate
expires after five years; renew it and replace the first two secrets. Windows
installers are not code-signed yet.

Versions follow [Semantic Versioning](https://semver.org); while Puntual is
below 1.0, only the latest release is supported.

## Comments

Comment only what the code cannot say for itself: a Woffu API quirk, an ordering
constraint, an invariant that is easy to break. No comment that restates the
code, and no history; that belongs in the commit message.
