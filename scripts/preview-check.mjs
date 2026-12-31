// Exercise the built WebView without touching a real clipboard, model, or shared file.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { preview } from "vite";

const server = await preview({
  build: { outDir: process.env.GGGCLIP_TEST_DIST || "dist" },
  preview: { host: "127.0.0.1", port: 0, open: false },
});
const base = server.resolvedUrls.local[0];
let browser;
try {
  browser = await chromium.launch({ channel: process.env.GGGCLIP_BROWSER || "chrome", headless: true });
  const p = await browser.newPage({ locale: "zh-CN", viewport: { width: 1024, height: 740 } });
  p.on("pageerror", (err) => {
    console.error(err);
    process.exitCode = 1;
  });
  p.setDefaultTimeout(3000);
  await p.addInitScript(() => {
    const hooks = {},
      listeners = {};
    let callback = 1;
    const inset = Number(new URLSearchParams(location.search).get("inset"));
    const fit = new URLSearchParams(location.search).has("inset");
    window.calls = [];
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener(event) {
        delete listeners[event];
      },
    };
    window.emit = (event, payload) => listeners[event]?.({ event, payload });
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "preview" }, currentWebview: { label: "preview" } },
      transformCallback(fn) {
        hooks[callback] = fn;
        return callback++;
      },
      convertFileSrc(id, protocol) {
        window.calls.push(["media", { id, protocol }]);
        if (id === "14") return window.videoSample;
        if (id === "12") return window.audioSample;
        return protocol + "://localhost/" + id;
      },
      async invoke(name, args = {}) {
        window.calls.push([name, args]);
        switch (name) {
          case "plugin:event|listen":
            listeners[args.event] = hooks[args.handler];
            return 1;
          case "plugin:window|inner_size":
            return { width: innerWidth * 2, height: (innerHeight + inset) * 2 };
          case "plugin:window|set_size":
            if (fit) {
              const { width, height } = args.value.size;
              await window.applySize(width, height - inset);
            }
            return;
          case "plugin:window|current_monitor":
            return {
              name: "test",
              scaleFactor: 2,
              size: { width: 3200, height: 2000 },
              position: { x: 0, y: 0 },
              workArea: { size: { width: 2800, height: 1800 }, position: { x: 0, y: 0 } },
            };
          case "plugin:window|outer_size":
            return { width: innerWidth * 2, height: (innerHeight + Math.max(inset, 24)) * 2 };
          case "plugin:window|outer_position":
            return { x: 1000, y: 600 };
          case "take_custom_share": {
            const selected = window.custom === args.id;
            if (selected) window.custom = null;
            return selected;
          }
          case "clip_action":
            return args.id === 3 ? 13 : args.id;
          case "pending_preview":
            return fit ? 6 : 1;
          case "sources":
            return [];
          case "list":
            return {
              clips: window.previewFiles ?? [
                { id: 4, kind: "file", preview: "记录.txt", capturedAt: 123456789, filePath: "/demo/记录.txt" },
              ],
              more: false,
            };
          case "snapshot":
            return {
              categories: [{ id: 0, name: "历史", icon: "history" }],
              settings: {
                capture: true,
                sharing: true,
                shareMinutes: 15,
                cardDetails: true,
                shareQr: true,
                model: { enabled: true, model: "Demo" },
              },
              appendId: window.appendId ?? null,
            };
          case "detail": {
            const id = args.id;
            if (id === 9) await new Promise((r) => (window.releaseSlowRequest = r));
            const kind = {
              1: "file",
              2: "image",
              3: "html",
              4: "file",
              5: "file",
              6: "file",
              7: "link",
              8: "file",
              9: "color",
              10: "file",
              11: "file",
              12: "file",
              14: "file",
              15: "file",
              16: "file",
              17: "file",
              18: "file",
              13: "text",
            }[id];
            const text =
              {
                1: "/demo/剪贴板管理.md",
                2: "256 × 256",
                3: "明天下午有个项目评审会。",
                4: "/demo/记录.txt",
                5: "/demo/photo.png",
                6: fit ? "/demo/GGGclip_windows_x64_setup.exe" : "/demo/empty.bin",
                7: "https://example.com",
                8: "/demo/long.md",
                10: "/demo/readonly.markdown",
                11: "/demo/missing.txt",
                12: "/demo/audio.wav",
                14: "/demo/test.webm",
                15: "/demo/broken.avi",
                16: "/demo/empty.txt",
                17: "/demo/unreadable.png",
                18: "/demo/slow.txt",
                13: "edited",
              }[id] || "#ffffff";
            return {
              clip: {
                id,
                kind,
                source: "Xcode",
                sourceId: "com.apple.dt.Xcode",
                sharePath: id === 7 ? "/demo/document.txt" : null,
                capturedAt: Date.now() - 180000,
                preview: text.split("/").pop(),
              },
              text,
              summary: fit || [2, 3].includes(id) ? "这是一条用于测试的 AI 描述。" : null,
              html: id === 3 ? "<b>项目评审</b>" : null,
            };
          }
          case "open_clip":
            if (args.id === 11) throw "原文件已移动或删除";
            return;
          case "file_preview":
            if (args.id === 11) throw "原文件已移动或删除";
            if (args.id === 18) return new Promise((resolve) => (window.releaseSlowFile = resolve));
            return {
              10: {
                kind: "markdown",
                stamp: null,
                text:
                  "# 标题\n\n| 文件 | 内容 |\n|---|---|\n| 第一列 | " +
                  "sample ".repeat(35) +
                  "|\n\n```text\n" +
                  "long_test".repeat(72) +
                  "\n```\n",
              },
              12: { kind: "audio" },
              14: { kind: "video" },
              15: { kind: "video" },
              16: { kind: "text", text: "", truncated: false },
              17: { kind: "image", png: "broken" },
              1: {
                kind: "markdown",
                stamp: "abc",
                text: "# 会议记录\n\n讨论内容\n\n- 第一项\n- 第二项\n\n![本地图片](https://example.invalid/a.png)\n\n**请确认**",
              },
              4: {
                kind: "text",
                text: "第一行\n<script>no()</script>\n" + "说明文字 123\n".repeat(80),
                truncated: true,
              },
              5: {
                kind: "image",
                png: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
              },
              6: { kind: "unsupported" },
              8: {
                kind: "markdown",
                stamp: "long",
                text:
                  "# 大纲\n\n" +
                  "段落\n\n".repeat(1600) +
                  "\n```text\n" +
                  "# a\n".repeat(3100) +
                  "\n```\n\n" +
                  "段落\n\n".repeat(24000) +
                  "\n# 结尾\n",
              },
            }[args.id];
          case "share_list":
            if (fit && !window.loadedShares) {
              window.loadedShares = true;
              await new Promise((r) => (window.releaseShares = r));
            }
            return structuredClone(window.shares || []);
          case "share_network":
            return "en0 · 192.0.2.10";
          case "share_action": {
            const item = window.shares?.find((item) => item.id === args.id);
            if (item && args.action === "pause") {
              if (item.status === "active") item.status = "paused";
              for (const download of item.downloads) if (download.status === "sending") download.status = "interrupted";
            }
            if (item && args.action === "resume") item.status = "active";
            if (args.action === "clear") window.shares = window.shares.filter((r) => r.status === "active");
            if (args.action === "stop_all") window.shares.forEach((r) => (r.status = "ended"));
            window.emit("shares-changed");
            return;
          }
          case "share_create":
            window.shares = [
              {
                id: "x",
                name: "剪贴板管理.md",
                path: "/demo/剪贴板管理.md",
                status: "active",
                hasShared: true,
                expires: Date.now() + 120000,
                created: Date.now(),
                url: "http://example.invalid/test",
                downloads: [],
              },
            ];
            window.emit("shares-changed");
            return structuredClone(window.shares);
          case "plugin:dialog|message":
            return window.discard ? "放弃修改" : "继续编辑";
          case "app_icon":
            return new ArrayBuffer(0);
          case "clip_image":
            return Uint8Array.from(
              atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="),
              (c) => c.charCodeAt(0)
            ).buffer;
          case "recognize_image":
            return "预览识别结果";
          case "model_translate":
            return "Translation demo";
          case "markdown_save":
            if (window.conflict) throw "原文件已被修改";
            return "new";
          case "close_auxiliary":
            return window.emit("tauri://close-requested");
          default:
            return void 0;
        }
      },
    };
  });
  await p.goto(base + "?pane=preview&item=1");
  const q = (s) => p.locator(s);
  const show = (id) => p.evaluate((id) => window.emit("preview-item", id), id);
  const checkLayout = async (name) => {
    const fits = await q(".dialog-body").evaluate(
      (el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight
    );
    assert(fits, name + " preview overflowed");
  };
  await q("#markdown-source").waitFor();
  assert(await q("#preview-save").isDisabled());
  assert.equal(await q("#markdown-render img").count(), 0);
  assert.deepEqual(await q(".markdown-pane h3").allTextContents(), ["Markdown 源码", "实时预览"]);
  assert.equal(await q("#markdown-source").evaluate((el) => el.selectionStart), 0);
  await q("#markdown-grip").press("ArrowRight");
  assert.equal(await q("#markdown-grip").getAttribute("aria-valuenow"), "55");
  await q("#markdown-source").fill("# 会议草稿\n\n**明天** 14 点\n\n- 产品评审\n- 需求梳理");
  assert(await q("#preview-save").isEnabled());
  await checkLayout("md");
  assert.equal(await q("#preview-source .source-app").getAttribute("data-source-id"), "com.apple.dt.Xcode");
  await p.evaluate(() => (window.custom = 1));
  await show(1);
  await q("#file-share-minutes").waitFor();
  assert(await q("#file-share-start").isDisabled());
  await q("#file-share-minutes").fill("1441");
  assert(await q("#file-share-start").isDisabled());
  await q("#file-share-minutes").fill("17");
  await q("#file-share-start").click();
  assert.equal(await p.evaluate(() => window.calls.find(([name]) => name === "share_create")[1].minutes), 17);
  await q("#file-share-copy").waitFor();
  await q("#file-share-qr").click();
  await q("#preview-share-code canvas").waitFor();
  await p.keyboard.press("Escape");
  assert.equal(await q("#preview-share-code").count(), 0);
  assert((await q("#markdown-source").inputValue()).includes("会议草稿"));
  assert.equal(await p.evaluate(() => window.calls.some((c) => c[0] === "close_auxiliary")), false);
  await q("#file-share-stop").click();
  await q("#file-share-resume").click();
  await q("#file-share-qr").click();
  await p.evaluate(() => {
    window.shares[0].status = "expired";
    window.shares[0].downloads = [{ peer: "192.0.2.2", status: "sending", started: Date.now() }];
    window.emit("shares-changed");
  });
  await q("#file-share-cancel").click();
  assert.equal(await q("#preview-share-code").count(), 0);
  await q(".preview-transfers .interrupted").waitFor();
  assert((await q("#markdown-source").inputValue()).includes("会议草稿"));
  await show(2);
  assert(await q("#markdown-source").isVisible());
  await p.keyboard.press("Escape");
  await p.waitForFunction(() => window.calls.filter((c) => c[0] === "plugin:dialog|message").length >= 2);
  assert.equal(await p.evaluate(() => window.calls.some((c) => c[0] === "plugin:window|destroy")), false);
  await p.evaluate(() => (window.conflict = true));
  await q("#preview-save").click();
  assert(await q("#preview-save").isEnabled());
  assert.match(await q("#file-error").innerText(), /已被修改/);
  await p.evaluate(() => (window.conflict = false));
  await q("#preview-save").click();
  assert(await q("#preview-save").isDisabled());
  assert(await q("#file-error").isHidden());
  await p.setViewportSize({ width: 680, height: 560 });
  await show(2);
  await q("#ocr-toggle").waitFor();
  await checkLayout("image");
  await q("#ocr-toggle").click();
  await q("#ocr-text").fill("edited");
  await q("#ocr-toggle").click();
  await q("#ocr-toggle").click();
  assert.equal(await q("#ocr-text").inputValue(), "edited");
  await q("#ocr-translate").click();
  await q("#translation-copy").waitFor();
  assert.equal(await q("#target-language option").count(), 32);
  await checkLayout("translation");
  await p.keyboard.press("Escape");
  assert.equal(await q("#translation").count(), 0);
  assert.equal(await q("#ocr-text").inputValue(), "edited");
  await show(3);
  await q("#preview-text").waitFor();
  await checkLayout("text");
  await q("#preview-text").fill("edited");
  await p.evaluate(() => {
    window.appendId = 3;
    window.emit("history-changed");
  });
  assert(await q("#preview-save").isDisabled());
  await p.evaluate(() => {
    window.appendId = null;
    window.emit("history-changed");
  });
  await q("#preview-save").click();
  assert.equal(await q(".preview-summary").count(), 0);
  await q("#preview-text").fill("edited a second time");
  await q("#preview-save").click();
  assert.equal(await p.evaluate(() => window.calls.filter(([name]) => name === "clip_action").at(-1)[1].id), 13);
  await show(9);
  await show(4);
  await q(".file-text").waitFor();
  await p.evaluate(() => window.releaseSlowRequest());
  assert.equal(await q(".file-text").count(), 1);
  assert.equal(await q(".file-text script").count(), 0);
  await checkLayout("file");
  await show(5);
  await q("#file-display img").waitFor();
  assert(await q("#file-display img").evaluate((img) => img.complete && img.naturalWidth > 0));
  await show(6);
  await p.setViewportSize({ width: 360, height: 280 });
  await q("#file-share-start").waitFor();
  await checkLayout("small");
  await p.waitForFunction(() =>
    window.calls.some(([name, args]) => name === "plugin:window|set_size" && args.value?.size?.height < 480)
  );
  await p.setViewportSize({ width: 680, height: 560 });
  await show(7);
  await q("#reveal-share").click();
  assert(
    await p.evaluate(() => window.calls.some(([name, args]) => name === "open_clip" && args.reveal && args.id === 7))
  );
  await q("#preview-text").fill("draft");
  assert(await q("#reveal-share").isHidden());
  await p.evaluate(() => (window.discard = true));
  await show(4);
  await q(".file-text").waitFor();

  // Render actual local media in the browser with a silent test signal and a
  // flat-color video frame. No microphone, file library or native app is used.
  const mediaFixtures = async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 160;
    canvas.height = 90;
    const ctx = canvas.getContext("2d");
    const stream = canvas.captureStream(10);
    const recorder = new MediaRecorder(stream, { mimeType: "video/webm" });
    const video = new Promise((resolve) => (recorder.ondataavailable = (event) => resolve(event.data)));
    recorder.start();
    for (let i = 0; i < 4; i++) {
      ctx.fillStyle = i % 2 ? "#2455ac" : "#1a2436";
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      await new Promise((resolve) => setTimeout(resolve, 110));
    }
    recorder.stop();
    window.videoSample = URL.createObjectURL(await video);
    stream.getTracks().forEach((track) => track.stop());
    const header = [
      82, 73, 70, 70, 36, 32, 0, 0, 87, 65, 86, 69, 102, 109, 116, 32, 16, 0, 0, 0, 1, 0, 1, 0, 64, 31, 0, 0, 64, 31, 0,
      0, 1, 0, 8, 0, 100, 97, 116, 97, 0, 32, 0, 0,
    ];
    window.audioSample = URL.createObjectURL(
      new Blob([Uint8Array.from(header), new Uint8Array(8192).fill(128)], { type: "audio/wav" })
    );
  };
  await p.evaluate(mediaFixtures);
  await show(12);
  await p.waitForFunction(() => document.querySelector("#file-display audio")?.readyState >= 1);
  assert.equal(await q("#file-display audio").evaluate((audio) => audio.offsetHeight), 76);
  assert(await q(".compact-file").isVisible());
  await show(14);
  await p.waitForFunction(() => document.querySelector("#file-display video")?.videoWidth === 160);
  assert.equal(await q(".compact-file").count(), 0);
  assert(await q("#file-display video").evaluate((video) => video.controls && video.playsInline));
  await q("#file-display video").evaluate(async (video) => {
    video.loop = true;
    await video.play();
    window.dispatchEvent(new Event("blur"));
    video.dispatchEvent(new Event("webkitbeginfullscreen"));
    window.dispatchEvent(new Event("blur"));
    await new Promise((resolve) => setTimeout(resolve, 240));
  });
  assert.equal(await q("#file-display video").evaluate((video) => video.paused), false);
  const closed = () => p.evaluate(() => window.calls.filter(([name]) => name === "close_auxiliary").length);
  const before = await closed();
  await p.keyboard.press("Escape");
  assert.equal(await closed(), before);
  await q("#file-display video").evaluate((video) => {
    video.dispatchEvent(new Event("webkitendfullscreen"));
    window.dispatchEvent(new Event("blur"));
  });
  await p.waitForFunction(() => document.querySelector("#file-display video")?.paused);
  await show(15);
  await q("#file-display .muted").waitFor();
  assert(await q("#preview-open").isVisible());
  assert(await q(".compact-file").isVisible());
  assert(
    await p.evaluate(() =>
      window.calls.some(([name, args]) => name === "media" && args.protocol === "gggmedia" && args.id === "14")
    )
  );
  await show(11);
  await p.waitForFunction(() => document.querySelector("#file-display")?.innerText.includes("已移动"));
  assert(await q("#quick-look").isHidden());
  await q("#preview-reveal").click();
  assert.match(await q("#file-error").innerText(), /已移动/);
  await show(16);
  await p.waitForFunction(() => document.querySelector("#file-display")?.innerText === "空文件");
  assert(await q(".compact-file").isVisible());
  await show(17);
  await p.waitForFunction(() => document.querySelector("#file-display")?.innerText.includes("无法解码图片"));
  assert(await q("#preview-open").isVisible());
  await show(18);
  await p.waitForFunction(() => typeof window.releaseSlowFile === "function");
  await p.setViewportSize({ width: 600, height: 480 });
  await show(10);
  await q("#markdown-source[readonly]").waitFor();
  await p.evaluate(() => window.releaseSlowFile({ kind: "text", text: "stale", truncated: false }));
  assert.equal(await q("#preview-save").count(), 0);
  assert(await q("#preview-open").isVisible());
  assert(await q(".file-excerpt").isVisible());
  assert(await q(".markdown-table").evaluate((el) => el.scrollWidth > el.clientWidth));
  assert(await q("#markdown-render pre").evaluate((el) => el.scrollWidth > el.clientWidth));
  assert(await q("#markdown-render").evaluate((el) => el.scrollWidth <= el.clientWidth));
  for (let i = 0; i < 8; i++) await q("#markdown-grip").press("ArrowLeft");
  assert(
    await q(".markdown-pane")
      .first()
      .evaluate((el) => el.clientWidth >= 220)
  );
  await q("#markdown-grip").dblclick();
  assert.equal(await q("#markdown-grip").getAttribute("aria-valuenow"), "50");
  await checkLayout("read-only Markdown");
  await p.setViewportSize({ width: 1024, height: 740 });
  await show(8);
  await q(".markdown-section h1").first().waitFor();
  assert((await q(".markdown-section").count()) > 5);
  assert(await q("#markdown-render").evaluate((el) => !el.textContent.includes("结尾")));
  await q("#markdown-render").evaluate((el) => (el.scrollTop = el.scrollHeight));
  await q(".markdown-section h1").filter({ hasText: "结尾" }).waitFor({ state: "attached" });
  assert.equal(await q("#render-more").count(), 0);

  // Feed native window sizes back to the webview. On some macOS versions
  // Tauri reports the title bar as part of the inner size at Retina scale.
  await p.exposeFunction("applySize", (width, height) => p.setViewportSize({ width, height }));
  for (const inset of [28, 0]) {
    await p.setViewportSize({ width: 680, height: 560 - inset });
    await p.goto(base + "?pane=preview&item=6&inset=" + inset);
    await p.waitForFunction(() => window.releaseShares && innerHeight < 400);
    const collapsed = p.viewportSize().height;
    await p.evaluate(() => window.releaseShares());
    await q("#file-share-start").waitFor();
    await p.waitForFunction((old) => innerHeight > old, collapsed);
    const layout = await p.evaluate(() => {
      const dialog = document.querySelector("dialog");
      const summary = document.querySelector(".preview-summary");
      return {
        overflow: dialog.scrollHeight - dialog.clientHeight,
        bottom: innerHeight - summary.getBoundingClientRect().bottom,
        width: innerWidth,
      };
    });
    assert.equal(layout.overflow, 0, "compact preview crops the AI summary or its bottom padding");
    assert(layout.bottom >= 15 && layout.bottom <= 17, JSON.stringify(layout));
    assert.equal(layout.width, 680);
    await show(4);
    await q(".file-text").waitFor();
    await p.waitForFunction(() => innerHeight >= 500);
  }

  // The main panel has its own event handler. An empty search accepts preview,
  // while nonempty searches must still allow spaces.
  await p.goto(base);
  await q("#clip-4 .card-title").waitFor();
  const excerpt = await q("#clip-4 .card-text").textContent();
  assert.match(excerpt, /第一行/);
  assert.equal(Array.from(excerpt).length, 180);
  assert.doesNotMatch(excerpt, /\s\s|\n/);
  await q("#query").press("Space");
  await p.waitForFunction(() => window.calls.some((c) => c[0] === "open_auxiliary"));
  await q("#query").fill("hello");
  await q("#query").press("Space");
  assert.equal(await q("#query").inputValue(), "hello ");
  assert.equal(await p.evaluate(() => window.calls.filter((c) => c[0] === "open_auxiliary").length), 1);
  await p.setViewportSize({ width: 720, height: 620 });
  await q("#query").fill("");
  await q("#clip-4").click({ button: "right" });
  await p.getByRole("menuitem", { name: "生成局域网分享链接" }).click();
  assert.equal(await q(".nested-menu [role=menuitem]").count(), 8);
  assert(await p.getByRole("menuitem", { name: "15 分钟（默认）" }).isVisible());
  await p.getByRole("menuitem", { name: "自定义…" }).click();
  await p.waitForFunction(() =>
    window.calls.some(([name, args]) => name === "open_auxiliary" && args.item === 4 && args.share === "custom")
  );
  await p.evaluate(() => {
    window.shares = [
      {
        id: "shared-text",
        path: "/demo/记录.txt",
        name: "记录.txt",
        hasShared: true,
        status: "active",
        expires: Date.now() + 120000,
        downloads: [{ status: "finished" }],
      },
    ];
    window.emit("shares-changed");
  });
  await p.waitForFunction(() => document.querySelector("#clip-4 .card-detail")?.textContent.includes("已发送 1 次"));
  await q("#clip-4").click({ button: "right" });
  await p.getByRole("menuitem", { name: "停止分享" }).click();
  await p.waitForFunction(() => document.querySelector("#clip-4 .card-detail")?.textContent.includes("已暂停"));
  assert.equal(await p.evaluate(() => window.calls.filter(([name]) => name === "file_preview").length), 1);

  // A file card should show the same still frame as the full media preview.
  await p.evaluate(mediaFixtures);
  await p.evaluate(() => {
    window.previewFiles = [
      [14, "demo.webm"],
      [12, "audio.wav"],
      [5, "image.png"],
      [6, "data.bin"],
    ].map(([id, name]) => ({
      id,
      kind: "file",
      preview: name,
      capturedAt: id,
      filePath: "/demo/" + name,
    }));
    window.emit("history-changed");
  });
  await q("#clip-14 canvas").waitFor();
  assert(await q("#clip-14 canvas").evaluate((canvas) => canvas.width === 520 && canvas.height === 293));
  await q("#clip-12 .muted").waitFor();
  assert.match(await q("#clip-12 .muted").textContent(), /音频/);
  await q("#clip-5 .card-media img").waitFor();
  assert.equal(await q("#clip-5 .card-title").innerText(), "image.png");
  assert.equal(await q("#clip-6 .card-text").innerText(), "data.bin");

  // Use the production sharing window with simulated Tauri file drops.
  await p.setViewportSize({ width: 720, height: 480 });
  await p.goto(base + "?pane=sharing");
  await q(".sharing-empty").waitFor();
  await q("#manage-duration-trigger").click();
  await p.keyboard.press("End");
  await p.keyboard.press("Enter");
  await q("#manage-custom").waitFor();
  assert.equal(await q("#manage-custom").inputValue(), "");
  const drop = (event) =>
    p.evaluate(
      (event) =>
        window.emit(event, {
          position: { x: 14, y: 20 },
          paths: ["/demo/剪贴板管理.md", "/demo/剪贴板管理.md"],
        }),
      event
    );
  await drop("tauri://drag-enter");
  assert.equal(await q("#drop-header.targeted").count(), 0);
  await q("#manage-custom").fill("12");
  await drop("tauri://drag-enter");
  assert.equal(await q("#drop-header.targeted").count(), 1);
  await drop("tauri://drag-drop");
  await q(".sharing-list article").waitFor();
  assert.deepEqual(await p.evaluate(() => window.calls.find(([name]) => name === "share_create")[1]), {
    paths: ["/demo/剪贴板管理.md"],
    minutes: 12,
  });
  assert.equal(await q("#manage-duration").inputValue(), "15");
  await q('[data-share-action="copy"]').click();
  assert.match(await q("#share-message").innerText(), /局域网/);
  await q('[data-share-action="qr"]').click();
  await q("#preview-share-code canvas").waitFor();
  await p.keyboard.press("Escape");
  assert.equal(await q("#preview-share-code").count(), 0);
  await q('[data-share-action="pause"]').click();
  await q('[data-share-action="resume"]').click();
  await p.setViewportSize({ width: 490, height: 260 });
  await q('[data-share-action="qr"]').waitFor();
  await checkLayout("sharing");
  await p.evaluate(() => {
    window.shares[0].status = "expired";
    window.shares[0].downloads = [{ peer: "192.0.2.2", status: "sending", started: Date.now() }];
    window.emit("shares-changed");
  });
  await p.waitForFunction(() => document.querySelector(".sharing-description")?.innerText.includes("下载中"));
  assert(await q("#share-clear").isDisabled());
  await q("#share-stop-all").click();
  await p.evaluate(() => {
    window.shares[0].downloads[0].status = "interrupted";
    window.emit("shares-changed");
  });
  await q("#share-clear").click();
  await q(".sharing-empty").waitFor();
  console.log("History, preview and sharing scenarios passed.");
} finally {
  await browser?.close();
  await server.close();
}
