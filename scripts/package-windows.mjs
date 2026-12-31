// Native Windows uses the MSVC toolchain. On macOS/Linux the MinGW
// build needs a matching x64 WebView2 loader beside the executable.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { join, relative, resolve } from "node:path";

const native = process.platform === "win32";
const target = "x86_64-pc-windows-" + (native ? "msvc" : "gnu");
const root = resolve(process.env.CARGO_TARGET_DIR || "src-tauri/target");
const release = join(root, target, "release");
const output = join(root, "release/bundle/windows");
const { version, bundle } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
const name = `GGGclip_${version}_windows_x64`;
const run = (cmd, args, cwd) => execFileSync(cmd, args, { cwd, stdio: "inherit" });

// Cargo runs inside src-tauri, while the preparation scripts run at the
// project root. Resolve relative target overrides once for both processes.
process.env.CARGO_TARGET_DIR = root;
const ocr = join(root, "windows-ocr");
const languages = ["eng", "chi_sim", "chi_tra"];
run(process.env.PYTHON || (native ? "python" : "python3"), ["scripts/build-win-ocr.py"]);
run(process.execPath, ["scripts/windows-ocr-data.mjs"]);
const licenses = readdirSync(join(ocr, "licenses"));
for (const component of ["tesseract", "leptonica", "libpng", "zlib", "mingw-w64", "tessdata-fast"]) {
  if (!licenses.some((file) => file === component + ".txt" || file.startsWith(component + "-"))) {
    throw new Error(`缺少 OCR 许可文件 ${component}`);
  }
}
for (const file of [
  "tesseract.exe",
  ...languages.map((lang) => `tessdata/${lang}.traineddata`),
  ...licenses.map((file) => `licenses/${file}`),
]) {
  const item = statSync(join(ocr, file));
  if (!item.isFile() || item.size === 0) throw new Error(`无效的 OCR 资源文件 ${file}`);
}
// Map the directory itself, not a glob, to retain the tessdata/ and
// licenses/ subdirectories beside tesseract.exe in the NSIS installer.
const resources = { [relative("src-tauri", ocr).replaceAll("\\", "/")]: "ocr" };
run(process.execPath, [
  "scripts/tauri.mjs",
  "build",
  "--ci",
  "--target",
  target,
  "--bundles",
  "nsis",
  "--config",
  JSON.stringify({ bundle: { resources } }),
  ...(native ? [] : ["--no-sign", "--no-binary-patching"]),
  "--",
  "--locked",
]);
const nsis = join(release, "bundle/nsis");
const setups = readdirSync(nsis).filter((file) => file.endsWith("_x64-setup.exe") && file.includes(`_${version}_`));
if (setups.length !== 1) throw new Error("找不到当前版本的 x64 安装程序");
mkdirSync(output, { recursive: true });
const stage = mkdtempSync(join(output, ".build-"));
try {
  const setup = name + "_setup.exe";
  const portable = name + ".zip";
  copyFileSync(join(nsis, setups[0]), join(stage, setup));
  const folder = `GGGclip-${version}-x64`;
  mkdirSync(join(stage, folder));
  copyFileSync(join(release, "gggclip.exe"), join(stage, folder, "GGGclip.exe"));
  for (const [source, destination] of Object.entries(bundle.resources)) {
    copyFileSync(join("src-tauri", source), join(stage, folder, destination));
  }
  if (!native) copyFileSync(join(release, "WebView2Loader.dll"), join(stage, folder, "WebView2Loader.dll"));
  const portableOcr = join(stage, folder, "ocr");
  cpSync(ocr, portableOcr, { recursive: true });
  if (native) {
    const recognize = (args, input) =>
      execFileSync(join(portableOcr, "tesseract.exe"), [...args, "--tessdata-dir", "tessdata"], {
        cwd: portableOcr,
        encoding: "utf8",
        input,
        timeout: 45000,
        windowsHide: true,
      });
    const available = recognize(["--list-langs"]).split(/\r?\n/);
    for (const lang of languages) {
      if (!available.includes(lang)) throw new Error(`内置 OCR 未检测到语言 ${lang}`);
    }
    const text = recognize(["stdin", "stdout", "-l", "chi_sim+eng"], readFileSync("scripts/windows-ocr/mixed.png"));
    if (!text.replace(/\s/g, "").includes("中文识别测试ClipboardSearch2026")) {
      throw new Error("内置 OCR 未能识别中英文测试图片");
    }
  }
  if (native) run("tar.exe", ["-a", "-cf", portable, folder], stage);
  else run("zip", ["-q", "-r", portable, folder], stage);
  const files = [setup, portable];
  const sums = files.map(
    (file) =>
      createHash("sha256")
        .update(readFileSync(join(stage, file)))
        .digest("hex") +
      "  " +
      file
  );
  writeFileSync(join(stage, name + ".sha256"), sums.join("\n") + "\n");
  for (const file of [...files, name + ".sha256"]) {
    renameSync(join(stage, file), join(output, file));
    console.log(join(output, file));
  }
} finally {
  rmSync(stage, { recursive: true, force: true });
}
