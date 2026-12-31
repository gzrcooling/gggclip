import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtempSync, mkdirSync, copyFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { activeBundle, checkUpdate, install, inspect, signingIdentity } from "./mac-app.mjs";

const identifier = "test.invalid.gggclip." + randomUUID();
const root = mkdtempSync(join(tmpdir(), "gggclip-upgrade-"));
const run = (cmd, ...args) => execFileSync(cmd, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
const exe = (app) => join(app, "Contents/MacOS/Test");
const sign = process.env.APPLE_SIGNING_IDENTITY || signingIdentity([]);
const build = (name, version) => {
  const app = join(root, name, "Test.app");
  mkdirSync(join(app, "Contents/MacOS"), { recursive: true });
  copyFileSync(join(root, "Test"), exe(app));
  const plist = join(app, "Contents/Info.plist");
  writeFileSync(
    plist,
    JSON.stringify({
      CFBundleIdentifier: identifier,
      CFBundleShortVersionString: version,
      CFBundleVersion: version,
      CFBundleName: "Upgrade Fixture",
      CFBundlePackageType: "APPL",
      CFBundleExecutable: "Test",
      LSUIElement: true,
    })
  );
  run("/usr/bin/plutil", "-convert", "xml1", plist);
  run("/usr/bin/codesign", "--force", "--options", "runtime", "-s", sign, app);
  return app;
};
try {
  run(
    "/usr/bin/xcrun",
    "swiftc",
    "-parse-as-library",
    "-swift-version",
    "5",
    "scripts/mac-update-fixture.swift",
    "src-tauri/src/ShortcutRecorder.swift",
    "-o",
    join(root, "Test")
  );
  const original = build("original", "1.0");
  const installed = build("installed", "1.0");
  const fresh = build("new", "2.0");
  const config = { identifier, version: "2.0" };
  const previous = inspect(installed, identifier);
  checkUpdate(fresh, config, [previous]);
  assert.throws(() => checkUpdate(fresh, { ...config, version: "1.0" }, [previous]));
  assert.throws(() => inspect(fresh, identifier + ".other"));
  run(exe(original), "strokes");
  run(exe(installed), "write");
  try {
    run(exe(installed), "read");
    run("/usr/bin/xcrun", "swift", "scripts/mac-update.swift", "start", identifier, installed);
    assert(activeBundle(installed));
    install(fresh, installed, config);
    assert(activeBundle(installed));
    assert.equal(inspect(installed, identifier).version, "2.0");
    run(exe(installed), "read");
    console.log(
      "Signed 1.0 → 2.0 replacement, relaunch, noninteractive Keychain read and native shortcut checks passed."
    );
  } finally {
    run(exe(original), "remove");
    run("/usr/bin/xcrun", "swift", "scripts/mac-update.swift", "stop", identifier, installed);
  }
} finally {
  rmSync(root, { recursive: true, force: true });
}
