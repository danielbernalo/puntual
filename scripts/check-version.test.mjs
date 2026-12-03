import { describe, expect, it } from "vitest";
import { checkVersions, readVersions } from "./check-version.mjs";

const files = (pkg, cargo, tauri) => ({
  "package.json": JSON.stringify({ name: "puntual", version: pkg }),
  "src-tauri/Cargo.toml": `[package]\nname = "puntual"\nversion = "${cargo}"\n\n[dependencies]\nserde = { version = "1" }\n`,
  "src-tauri/tauri.conf.json": JSON.stringify({ productName: "Puntual", version: tauri }),
});

const read = (contents) => (path) => {
  if (!(path in contents)) throw new Error(`unexpected read: ${path}`);
  return contents[path];
};

describe("readVersions", () => {
  it("reads the package version, not a dependency version, from Cargo.toml", () => {
    expect(readVersions(read(files("0.2.0", "0.2.0", "0.2.0")))).toEqual({
      "package.json": "0.2.0",
      "src-tauri/Cargo.toml": "0.2.0",
      "src-tauri/tauri.conf.json": "0.2.0",
    });
  });
});

describe("checkVersions", () => {
  it("accepts matching versions without a tag", () => {
    const result = checkVersions(readVersions(read(files("0.2.0", "0.2.0", "0.2.0"))));
    expect(result).toEqual({ ok: true, version: "0.2.0", errors: [] });
  });

  it("accepts a tag that matches the version", () => {
    const result = checkVersions(readVersions(read(files("0.2.0", "0.2.0", "0.2.0"))), "v0.2.0");
    expect(result.ok).toBe(true);
  });

  it("accepts a full ref name for the tag", () => {
    const result = checkVersions(
      readVersions(read(files("0.2.0", "0.2.0", "0.2.0"))),
      "refs/tags/v0.2.0",
    );
    expect(result.ok).toBe(true);
  });

  it("rejects files that disagree and names each one", () => {
    const result = checkVersions(readVersions(read(files("0.2.0", "0.1.0", "0.2.0"))));
    expect(result.ok).toBe(false);
    expect(result.errors).toEqual([
      "Versions differ: package.json 0.2.0, src-tauri/Cargo.toml 0.1.0, src-tauri/tauri.conf.json 0.2.0",
    ]);
  });

  it("rejects a tag that does not match the version", () => {
    const result = checkVersions(readVersions(read(files("0.2.0", "0.2.0", "0.2.0"))), "v0.3.0");
    expect(result.ok).toBe(false);
    expect(result.errors).toEqual(['Tag "v0.3.0" does not match version 0.2.0 (expected "v0.2.0")']);
  });

  it("rejects a tag without the v prefix", () => {
    const result = checkVersions(readVersions(read(files("0.2.0", "0.2.0", "0.2.0"))), "0.2.0");
    expect(result.ok).toBe(false);
  });

  it("rejects a missing version", () => {
    const contents = files("0.2.0", "0.2.0", "0.2.0");
    contents["src-tauri/tauri.conf.json"] = JSON.stringify({ productName: "Puntual" });
    const result = checkVersions(readVersions(read(contents)));
    expect(result.ok).toBe(false);
    expect(result.errors).toEqual(["No version found in src-tauri/tauri.conf.json"]);
  });
});

describe("command line", () => {
  it("still checks when run through a symlink", async () => {
    const { mkdtempSync, symlinkSync, rmSync } = await import("node:fs");
    const { tmpdir } = await import("node:os");
    const { join, resolve } = await import("node:path");
    const { spawnSync } = await import("node:child_process");
    const dir = mkdtempSync(join(tmpdir(), "check-version-"));
    try {
      const link = join(dir, "check-version.mjs");
      // Vitest runs from the repository root; import.meta.url is not a file URL under jsdom.
      symlinkSync(resolve("scripts/check-version.mjs"), link);
      const run = spawnSync(process.execPath, [link, "v999.0.0"], { encoding: "utf8" });
      expect(run.status).toBe(1);
      expect(run.stderr).toContain('Tag "v999.0.0" does not match version');
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
