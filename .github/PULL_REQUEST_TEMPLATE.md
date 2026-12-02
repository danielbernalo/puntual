Closes #

## Type

<!-- Exactly one. Maintainers apply the matching type:* label. -->

- [ ] Bug fix — `type:bug`
- [ ] New feature — `type:feature`
- [ ] Documentation only — `type:docs`
- [ ] Refactoring — `type:refactor`
- [ ] Maintenance or tooling — `type:chore`
- [ ] Breaking change — `type:breaking-change`

## What this does

<!-- One to three bullets. What changes for someone using Puntual, not which files moved. -->

-

## How it was verified

<!-- The same commands CI runs. Tick only what you actually ran. -->

- [ ] `mkdir -p ../dist` (in `src-tauri/`; Tauri needs `dist/` to compile, or run `pnpm build` first)
- [ ] `cargo fmt --check` (in `src-tauri/`)
- [ ] `cargo clippy --all-targets -- -D warnings` (in `src-tauri/`)
- [ ] `cargo test` (in `src-tauri/`)
- [ ] `pnpm test`
- [ ] `pnpm build`
- [ ] Tested by hand with `pnpm tauri dev` on: <!-- Linux / macOS / Windows -->

## Woffu API

<!-- Delete if untouched. -->

<!--
If this calls a Woffu endpoint Puntual did not use before, or reads a field it
did not read before, name it here and add an anonymized fixture under
src-tauri/tests/fixtures/woffu/. Say what happens if Woffu changes or removes it.
-->

## Checklist

- [ ] Linked an issue above (or this is a trivial fix)
- [ ] The type above is set (a maintainer applies the `type:*` label)
- [ ] Conventional Commit messages
- [ ] Tests added or updated for the behavior change
- [ ] `CHANGELOG.md` updated under `[Unreleased]` if behavior changed
- [ ] README or CONTRIBUTING updated if usage or setup changed
- [ ] No Woffu tokens, cookies, `woffu-dump/` output, ids, names, email
      addresses or company hosts in the code, fixtures, commits, screenshots or
      this description
