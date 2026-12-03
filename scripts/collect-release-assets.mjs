#!/usr/bin/env node
// Usage: node scripts/collect-release-assets.mjs <artifacts-dir> <dist-dir>

import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from "node:fs";
import { basename, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

/** One per bundle and one dmg per macOS arch; keep in sync with release.yml (matrix and notes). */
export const EXPECTED = { AppImage: 1, deb: 1, rpm: 1, dmg: 2, msi: 1, exe: 1 };

const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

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

// Real paths so a symlinked checkout still runs; a non-file URL is only an import.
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
    for (const error of plan.errors) console.log(`::error::${error}`);
    process.exit(1);
  }
  mkdirSync(dist, { recursive: true });
  const entries = plan.files.map(({ from, name }) => {
    const target = join(dist, basename(name));
    copyFileSync(join(artifacts, from), target);
    return { name, sha256: createHash("sha256").update(readFileSync(target)).digest("hex") };
  });
  const sums = sha256sums(entries);
  writeFileSync(join(dist, "SHA256SUMS"), sums);
  process.stdout.write(sums);
}
