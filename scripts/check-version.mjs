#!/usr/bin/env node
// Checks that package.json, src-tauri/Cargo.toml and src-tauri/tauri.conf.json
// carry the same version and, when a tag is given, that the tag is "v<version>".
//
// Usage: node scripts/check-version.mjs [tag]
// The release workflow passes the pushed tag (e.g. v0.2.0 or refs/tags/v0.2.0).

import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const FILES = ["package.json", "src-tauri/Cargo.toml", "src-tauri/tauri.conf.json"];

/** Version declared in the [package] table of a Cargo.toml, ignoring dependencies. */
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

/** Reads the version of every file through `read(path) -> string`. */
export function readVersions(read) {
  return {
    "package.json": JSON.parse(read("package.json")).version,
    "src-tauri/Cargo.toml": cargoPackageVersion(read("src-tauri/Cargo.toml")),
    "src-tauri/tauri.conf.json": JSON.parse(read("src-tauri/tauri.conf.json")).version,
  };
}

/** Compares the versions with each other and with the optional tag. */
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

// Node resolves symlinks for the main module but not in process.argv[1], so
// compare real paths; otherwise a symlinked checkout would skip the check.
// Only a file: module can be the script being run; any other URL (for example
// under a test runner) is an import, and importing must never throw.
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
