#!/usr/bin/env node
// Collects the installers built by the release workflow, checks that none is
// missing or duplicated, and writes SHA256SUMS next to them.
//
// Usage: node scripts/collect-release-assets.mjs <artifacts-dir> <dist-dir>
// <artifacts-dir> is where actions/download-artifact put the build artifacts
// (one folder per artifact). Nothing is written to <dist-dir> unless the whole
// set is complete.

import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from "node:fs";
import { basename, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

/**
 * Installers per file extension: one AppImage, deb, rpm, msi and setup.exe, and
 * one dmg per macOS architecture. Keep in sync with the build matrix and the
 * release notes in .github/workflows/release.yml.
 */
export const EXPECTED = { AppImage: 1, deb: 1, rpm: 1, dmg: 2, msi: 1, exe: 1 };

/** Sorts by file name; the plan and the SHA256SUMS lines share this order. */
const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

/**
 * Decides which artifact files are installers. `paths` are relative to the
 * artifacts directory, with "/" separators. Returns the files sorted by name;
 * each `name` is a bare file name, without directories.
 */
export function planAssets(paths, expected = EXPECTED) {
  const errors = [];
  const files = [];
  const sorted = [...paths].sort();
  for (const [ext, want] of Object.entries(expected)) {
    const found = sorted.filter((path) => path.endsWith(`.${ext}`));
    if (found.length !== want) {
      const list = found.length ? `: ${found.join(", ")}` : "";
      errors.push(`Expected ${want} .${ext} file(s), found ${found.length}${list}`);
      continue;
    }
    for (const from of found) files.push({ from, name: from.split("/").pop() });
  }
  const seen = new Set();
  for (const { name } of files) {
    if (seen.has(name)) errors.push(`Two installers are named ${name}`);
    seen.add(name);
  }
  files.sort(byName);
  return { ok: errors.length === 0, errors, files };
}

/** SHA256SUMS content in the format `sha256sum -c` reads, sorted by name. */
export function sha256sums(entries) {
  return [...entries]
    .sort(byName)
    .map(({ name, sha256 }) => `${sha256}  ${name}\n`)
    .join("");
}

function listFiles(root, dir = root) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return listFiles(root, path);
    return entry.isFile() ? [relative(root, path).split(sep).join("/")] : [];
  });
}

// Node resolves symlinks for the main module but not in process.argv[1], so
// compare real paths; otherwise a symlinked checkout would skip the run.
// Only a file: module can be the script being run; any other URL (for example
// under a test runner) is an import, and importing must never throw.
const isMain =
  import.meta.url.startsWith("file:") &&
  Boolean(process.argv[1]) &&
  realpathSync(fileURLToPath(import.meta.url)) === realpathSync(process.argv[1]);
if (isMain) {
  const [artifacts, dist] = process.argv.slice(2);
  if (!artifacts || !dist) {
    console.error("Usage: node scripts/collect-release-assets.mjs <artifacts-dir> <dist-dir>");
    process.exit(2);
  }
  const plan = planAssets(listFiles(artifacts));
  if (!plan.ok) {
    // GitHub Actions turns "::error::" lines on stdout into annotations.
    for (const error of plan.errors) console.log(`::error::${error}`);
    process.exit(1);
  }
  mkdirSync(dist, { recursive: true });
  const entries = plan.files.map(({ from, name }) => {
    // `name` is already a bare file name; basename() keeps every write inside dist.
    const target = join(dist, basename(name));
    copyFileSync(join(artifacts, from), target);
    return { name, sha256: createHash("sha256").update(readFileSync(target)).digest("hex") };
  });
  const sums = sha256sums(entries);
  writeFileSync(join(dist, "SHA256SUMS"), sums);
  process.stdout.write(sums);
}
