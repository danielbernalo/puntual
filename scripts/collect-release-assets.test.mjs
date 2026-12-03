import { describe, expect, it } from "vitest";
import { EXPECTED, planAssets, sha256sums } from "./collect-release-assets.mjs";

// Artifact paths as download-artifact lays them out for a release run.
const complete = [
  "puntual-linux-amd64-appimage/Puntual_0.1.0_amd64.AppImage",
  "puntual-linux-amd64-deb/Puntual_0.1.0_amd64.deb",
  "puntual-linux-x86_64-rpm/Puntual-0.1.0-1.x86_64.rpm",
  "puntual-darwin-aarch64-dmg/Puntual_0.1.0_aarch64.dmg",
  "puntual-darwin-x64-dmg/Puntual_0.1.0_x64.dmg",
  "puntual-windows-x64-msi/Puntual_0.1.0_x64_en-US.msi",
  "puntual-windows-x64-nsis/Puntual_0.1.0_x64-setup.exe",
  "puntual-darwin-x64-app/Puntual.app/Contents/MacOS/puntual",
  "puntual-darwin-x64-app/Puntual.app/Contents/Info.plist",
];

describe("EXPECTED", () => {
  it("lists one installer per bundle and one dmg per macOS architecture", () => {
    expect(EXPECTED).toEqual({ AppImage: 1, deb: 1, rpm: 1, dmg: 2, msi: 1, exe: 1 });
  });
});

describe("planAssets", () => {
  it("picks every installer by name and ignores the rest", () => {
    const plan = planAssets(complete);
    expect(plan.errors).toEqual([]);
    expect(plan.ok).toBe(true);
    expect(plan.files.map((file) => file.name)).toEqual([
      "Puntual-0.1.0-1.x86_64.rpm",
      "Puntual_0.1.0_aarch64.dmg",
      "Puntual_0.1.0_amd64.AppImage",
      "Puntual_0.1.0_amd64.deb",
      "Puntual_0.1.0_x64-setup.exe",
      "Puntual_0.1.0_x64.dmg",
      "Puntual_0.1.0_x64_en-US.msi",
    ]);
    expect(plan.files.find((file) => file.name === "Puntual_0.1.0_x64.dmg").from).toBe(
      "puntual-darwin-x64-dmg/Puntual_0.1.0_x64.dmg",
    );
  });

  it("fails when an installer is missing", () => {
    const plan = planAssets(complete.filter((path) => !path.endsWith("_x64.dmg")));
    expect(plan.ok).toBe(false);
    expect(plan.errors).toEqual([
      "Expected 2 .dmg file(s), found 1: puntual-darwin-aarch64-dmg/Puntual_0.1.0_aarch64.dmg",
    ]);
  });

  it("fails when there are more installers of a kind than expected", () => {
    const plan = planAssets([...complete, "puntual-extra/Puntual_0.1.0_other.deb"]);
    expect(plan.ok).toBe(false);
    expect(plan.errors).toEqual([
      "Expected 1 .deb file(s), found 2: puntual-extra/Puntual_0.1.0_other.deb, puntual-linux-amd64-deb/Puntual_0.1.0_amd64.deb",
    ]);
  });

  it("fails when two installers share a file name", () => {
    const plan = planAssets(
      [...complete, "puntual-extra/Puntual_0.1.0_x64.dmg"].filter(
        (path) => !path.endsWith("_aarch64.dmg"),
      ),
    );
    expect(plan.ok).toBe(false);
    expect(plan.errors).toEqual(["Two installers are named Puntual_0.1.0_x64.dmg"]);
  });
});

describe("sha256sums", () => {
  it("writes lines in the sha256sum format, sorted by name", () => {
    expect(sha256sums([
      { name: "b.deb", sha256: "bb" },
      { name: "a.msi", sha256: "aa" },
    ])).toBe("aa  a.msi\nbb  b.deb\n");
  });
});

describe("command line", () => {
  it("copies the installers and writes a SHA256SUMS that verifies them", async () => {
    const { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync } =
      await import("node:fs");
    const { tmpdir } = await import("node:os");
    const { dirname, join, resolve } = await import("node:path");
    const { createHash } = await import("node:crypto");
    const { spawnSync } = await import("node:child_process");
    const dir = mkdtempSync(join(tmpdir(), "collect-assets-"));
    try {
      for (const path of complete) {
        mkdirSync(join(dir, "artifacts", dirname(path)), { recursive: true });
        writeFileSync(join(dir, "artifacts", path), `contents of ${path}`);
      }
      // Vitest runs from the repository root; import.meta.url is not a file URL under jsdom.
      const script = resolve("scripts/collect-release-assets.mjs");
      const run = spawnSync(
        process.execPath,
        [script, join(dir, "artifacts"), join(dir, "dist")],
        { encoding: "utf8" },
      );
      expect(run.stderr).toBe("");
      expect(run.status).toBe(0);

      const dist = readdirSync(join(dir, "dist")).sort();
      expect(dist).toEqual([...planAssets(complete).files.map((f) => f.name), "SHA256SUMS"].sort());
      const sums = readFileSync(join(dir, "dist", "SHA256SUMS"), "utf8");
      expect(run.stdout).toBe(sums);
      for (const line of sums.trimEnd().split("\n")) {
        const [hash, name] = line.split("  ");
        const actual = createHash("sha256").update(readFileSync(join(dir, "dist", name))).digest("hex");
        expect(hash, name).toBe(actual);
      }
      expect(sums.trimEnd().split("\n")).toHaveLength(7);
      for (const { from, name } of planAssets(complete).files) {
        expect(readFileSync(join(dir, "dist", name), "utf8"), name).toBe(`contents of ${from}`);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("exits with an error and writes nothing when an installer is missing", async () => {
    const { mkdtempSync, mkdirSync, writeFileSync, existsSync, rmSync } = await import("node:fs");
    const { tmpdir } = await import("node:os");
    const { dirname, join, resolve } = await import("node:path");
    const { spawnSync } = await import("node:child_process");
    const dir = mkdtempSync(join(tmpdir(), "collect-assets-"));
    try {
      for (const path of complete.filter((p) => !p.endsWith(".msi"))) {
        mkdirSync(join(dir, "artifacts", dirname(path)), { recursive: true });
        writeFileSync(join(dir, "artifacts", path), "x");
      }
      const script = resolve("scripts/collect-release-assets.mjs");
      const run = spawnSync(
        process.execPath,
        [script, join(dir, "artifacts"), join(dir, "dist")],
        { encoding: "utf8" },
      );
      expect(run.status).toBe(1);
      expect(run.stdout).toBe("::error::Expected 1 .msi file(s), found 0\n");
      expect(existsSync(join(dir, "dist"))).toBe(false);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
