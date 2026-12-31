import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const invoke = (command, ...args) =>
  execFileSync(command, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
const codesign = (...args) => invoke("/usr/bin/codesign", ...args);
const helper = fileURLToPath(new URL("./mac-update.swift", import.meta.url));
const swift = (...args) => {
  try {
    invoke("/usr/bin/xcrun", "swift", helper, ...args);
  } catch (error) {
    throw new Error(error.stderr?.trim() || "macOS 更新失败");
  }
};
const physical = (path) => (existsSync(path) ? realpathSync(path) : resolve(path));

export function activeBundle(bundle) {
  const directory = physical(bundle) + "/Contents/MacOS/";
  return invoke("/bin/ps", "-A", "-o", "comm=")
    .split("\n")
    .some((exe) => exe.trim().startsWith(directory));
}

export function signingIdentity(previous) {
  const identities = [
    ...invoke("/usr/bin/security", "find-identity", "-v", "-p", "codesigning").matchAll(
      /"((?:Apple Development|Developer ID Application|Mac Developer): [^"]+)"/g
    ),
  ].map((match) => match[1]);
  const matching = identities.filter((name) => previous.some((info) => info?.signer === name));
  if (matching.length === 1) return matching[0];
  if (identities.length === 1) return identities[0];
  throw new Error("请检查本机证书，用 APPLE_SIGNING_IDENTITY 指定上次安装所用的签名身份。");
}

export function inspect(app, identifier, allowAdHoc = false) {
  const signature = codesign("-d", "-r-", app);
  const requirement = signature.match(/^designated => (.+)$/m)?.[1];
  if (!requirement && allowAdHoc) {
    console.warn("旧包使用临时签名。首次换用证书签名后可能需要重新授权一次。");
    return null;
  }
  if (!requirement?.startsWith('identifier "' + identifier + '"') || !requirement.includes("certificate")) {
    throw new Error("应用缺少与 GGGclip 匹配的证书签名，已停止更新。");
  }
  codesign("--verify", "--strict", app);
  const details = spawnSync("/usr/bin/codesign", ["-dv", "--verbose=4", app], { encoding: "utf8" }).stderr;
  const info = invoke("/usr/bin/plutil", "-convert", "json", "-o", "-", join(app, "Contents/Info.plist"));
  const plist = JSON.parse(info);
  if (plist.CFBundleIdentifier !== identifier) throw new Error("应用标识符不一致。");
  return {
    path: app,
    requirement,
    version: plist.CFBundleShortVersionString,
    team: details.match(/^TeamIdentifier=(.+)$/m)?.[1],
    signer: details.match(/^Authority=(.+)$/m)?.[1],
  };
}

// Check in both directions, including the same team and bundle identifier.
// Merely signing the new build does not preserve access to existing grants.
export function checkUpdate(app, config, previous) {
  const current = inspect(app, config.identifier);
  if (current.version !== config.version) throw new Error("构建产物的版本号与配置不符。");
  for (const old of previous.filter(Boolean)) {
    try {
      if (!old.team || current.team !== old.team) throw new Error();
      codesign("--verify", "--strict", "-R", "=" + old.requirement, app);
      if (old.path !== app && existsSync(old.path))
        codesign("--verify", "--strict", "-R", "=" + current.requirement, old.path);
    } catch {
      throw new Error("新旧版本不能相互验证签名身份，已停止更新，请使用原证书重新构建。");
    }
  }
  return current;
}

export function install(app, destination, config) {
  if (existsSync(destination) && lstatSync(destination).isSymbolicLink())
    throw new Error("安装目标是符号链接，请检查安装位置。");
  const previous = existsSync(destination) ? [inspect(destination, config.identifier)] : [];
  const directory = mkdtempSync(join(dirname(destination), ".GGGclip-update-"));
  const staged = join(directory, basename(destination));
  let committed = false;
  try {
    invoke("/usr/bin/ditto", app, staged);
    checkUpdate(staged, config, previous);
    swift("stop", config.identifier, destination);
    swift("swap", staged, destination);
    committed = true;
    checkUpdate(destination, config, []);
    swift("start", config.identifier, destination);
    committed = false;
  } finally {
    // Once the new process has touched the database, automatic downgrade
    // could open it using an older schema. Preserve the previous app on failure.
    if (committed && previous.length) console.warn("新版尚未确认启动，旧应用保留在 " + staged);
    else rmSync(directory, { recursive: true, force: true });
  }
}
