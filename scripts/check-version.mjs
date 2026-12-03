#!/usr/bin/env node
// Usage: node scripts/check-version.mjs [tag]

import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const FILES = ["package.json", "src-tauri/Cargo.toml", "src-tauri/tauri.conf.json"];

function cargoPackageVersion(toml) {
  let inPackage = false;
  for (const raw of toml.split(/\r?\n/)) {
    const line = raw.trim();
    if (line.startsWith("[")) {
      inPackage = line === "[package]";
      continue;
    }
    const match = inPackage && line.match(/^version\s*=\s*"([^"]+)"/);
    if (match) return match[1];
  }
  return undefined;
}

export function readVersions(read) {
  return {
    "package.json": JSON.parse(read("package.json")).version,
    "src-tauri/Cargo.toml": cargoPackageVersion(read("src-tauri/Cargo.toml")),
    "src-tauri/tauri.conf.json": JSON.parse(read("src-tauri/tauri.conf.json")).version,
  };
}

export function checkVersions(versions, tag) {
  const errors = [];
  for (const file of FILES) {
    if (!versions[file]) errors.push(`No version found in ${file}`);
  }
  if (errors.length) return { ok: false, version: undefined, errors };

  const distinct = new Set(FILES.map((file) => versions[file]));
  if (distinct.size > 1) {
    const list = FILES.map((file) => `${file} ${versions[file]}`).join(", ");
    errors.push(`Versions differ: ${list}`);
    return { ok: false, version: undefined, errors };
  }

  const version = versions[FILES[0]];
  if (tag !== undefined && tag !== "") {
    const name = tag.replace(/^refs\/tags\//, "");
    if (name !== `v${version}`) {
      errors.push(`Tag "${name}" does not match version ${version} (expected "v${version}")`);
    }
  }
  return { ok: errors.length === 0, version, errors };
}

// Real paths so a symlinked checkout still runs; a non-file URL is only an import.
const isMain =
  import.meta.url.startsWith("file:") &&
  Boolean(process.argv[1]) &&
  realpathSync(fileURLToPath(import.meta.url)) === realpathSync(process.argv[1]);
if (isMain) {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const result = checkVersions(
    readVersions((path) => readFileSync(join(root, path), "utf8")),
    process.argv[2],
  );
  if (result.ok) {
    console.log(`Version ${result.version} is consistent.`);
  } else {
    for (const error of result.errors) console.error(error);
    process.exit(1);
  }
}
