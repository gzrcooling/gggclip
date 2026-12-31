// Keep the same macOS identity and never rebuild a bundle under a live process.
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { run } from "@tauri-apps/cli";
import { activeBundle, checkUpdate, inspect, install, signingIdentity } from "./mac-app.mjs";

const env = process.env;
// A desktop shell may not have sourced rustup's environment file.
if (process.platform === "darwin") {
  const bin = join(env.CARGO_HOME || join(env.HOME, ".cargo"), "bin");
  if (existsSync(join(bin, "cargo")) && !env.PATH.split(":").includes(bin)) env.PATH += ":" + bin;
}
const update = process.argv[2] === "update-mac";
const args = update ? ["build", "--bundles", "app", "--ci", "--", "--locked"] : process.argv.slice(2);
const options = args.slice(0, args.includes("--") ? args.indexOf("--") : args.length);

function prepareSigning(preview) {
  const config = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
  const name = config.productName + ".app";
  const targetIndex = options.findIndex((arg) => ["-t", "--target"].includes(arg));
  const target =
    options.find((arg) => arg.startsWith("--target="))?.split("=")[1] ??
    (targetIndex < 0 ? "" : options[targetIndex + 1]);
  // Cross-built Windows installers have no macOS app bundle to sign.
  if (target && !target.endsWith("-apple-darwin")) return;
  const dir = resolve(env.CARGO_TARGET_DIR || "src-tauri/target");
  const bundleAt = (root) =>
    resolve(
      root,
      target,
      options.includes("--debug") || options.includes("-d") ? "debug" : "release",
      "bundle/macos",
      name
    );
  const original = bundleAt(dir);
  let bundle = original;
  if (activeBundle(original)) {
    env.CARGO_TARGET_DIR = join(dir, "updates");
    bundle = bundleAt(env.CARGO_TARGET_DIR);
    if (activeBundle(bundle)) throw new Error("两个构建目录的程序都在运行，请先退出旧版。");
    console.warn("当前进程来自构建目录，已将输出切换到 " + env.CARGO_TARGET_DIR);
  }
  if (preview) {
    if (update) throw new Error("本地更新必须使用与已安装版本兼容的证书签名。");
    console.warn("未签名的预览包不保证升级后保留系统授权。");
    return;
  }
  const destinations = [join("/Applications", name), join(env.HOME, "Applications", name)];
  const installed = destinations.filter(existsSync);
  if (update && installed.length > 1) throw new Error("发现两个安装位置，请先确认要保留的 GGGclip。");
  const paths = [...new Set([...installed, original, bundle])].filter(existsSync);
  const previous = paths.map((path) => inspect(path, config.identifier, true)).filter(Boolean);
  env.APPLE_SIGNING_IDENTITY ||= signingIdentity(previous);
  if (env.APPLE_SIGNING_IDENTITY === "-") throw new Error("临时签名无法在升级后保留辅助功能授权。");
  return () => {
    checkUpdate(bundle, config, previous);
    console.log("已验证 macOS 应用签名" + (previous.length ? "及升级兼容性" : "") + "。");
    if (update) {
      const destination = installed[0] ?? destinations[0];
      install(bundle, destination, config);
      console.log("已从 " + destination + " 启动 GGGclip " + config.version + "。");
    }
  };
}

try {
  if (update && process.platform !== "darwin") throw new Error("此命令适用于 macOS。");
  const sign =
    process.platform === "darwin" &&
    ["build", "bundle"].includes(args[0]) &&
    !options.some((arg) => ["--no-bundle", "--help", "-h"].includes(arg));
  const preview = env.GGGCLIP_UNSIGNED_PREVIEW === "1" && !env.APPLE_SIGNING_IDENTITY;
  const verify = sign ? prepareSigning(preview) : null;
  await run(args, "npm run tauri");
  verify?.();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
