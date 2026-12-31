// Build-time only. Both Windows distributions ship the verified local files.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const target = process.env.CARGO_TARGET_DIR || fileURLToPath(new URL("../src-tauri/target", import.meta.url));
const repo = "tesseract-ocr/tessdata_fast";
const revision = "87416418657359cb625c412a48b6e1d6d41c29bd";
const files = {
  "eng.traineddata": "7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2",
  "chi_sim.traineddata": "a5fcb6f0db1e1d6d8522f39db4e848f05984669172e584e8d76b6b3141e1f730",
  "chi_tra.traineddata": "529c5b5797d64b126065cd55f2bb4c7fd7b15790798091b1ff259941a829330b",
  LICENSE: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
};
const sha256 = (data) => createHash("sha256").update(data).digest("hex");

async function download(name, hash) {
  const sources = [
    `https://api.github.com/repos/${repo}/contents/${name}?ref=${revision}`,
    `https://cdn.jsdelivr.net/gh/${repo}@${revision}/${name}`,
  ];
  for (const url of sources) {
    try {
      const response = await fetch(url, {
        headers: { Accept: "application/vnd.github.raw+json" },
        signal: AbortSignal.timeout(45000),
      });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const data = new Uint8Array(await response.arrayBuffer());
      if (sha256(data) !== hash) throw new Error("SHA-256 校验失败");
      return data;
    } catch (error) {
      console.warn(url, error.message);
    }
  }
  throw new Error(`无法获取已校验的 OCR 文件 ${name}`);
}

async function prepare([name, hash]) {
  const relative = name === "LICENSE" ? "licenses/tessdata-fast.txt" : `tessdata/${name}`;
  const path = resolve(target, "windows-ocr", relative);
  if (existsSync(path) && sha256(readFileSync(path)) === hash) return;
  const data = await download(name, hash);
  mkdirSync(dirname(path), { recursive: true });
  const temp = `${path}.${process.pid}.part`;
  try {
    writeFileSync(temp, data);
    renameSync(temp, path);
  } finally {
    rmSync(temp, { force: true });
  }
}

await Promise.all(Object.entries(files).map(prepare));
console.log("已校验 Windows OCR 语言数据（简体中文、繁体中文、英文）及许可文件。");
