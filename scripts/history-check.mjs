// All window, history and credential calls use fixtures. No OS clipboard access.
import { writeFileSync } from "node:fs";
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { preview } from "vite";

// Use --diagnose for failure paths, or --guide for onboarding and help only.
const server = await preview({ preview: { host: "127.0.0.1", port: 0, open: false } });
const base = server.resolvedUrls.local[0];
let browser;
try {
  browser = await chromium.launch({ channel: process.env.GGGCLIP_BROWSER || "chrome", headless: true });
  const page = await browser.newPage({ locale: "zh-CN", viewport: { width: 564, height: 660 } });
  await runChecks(page);
} finally {
  await browser?.close();
  await server.close();
}

async function runChecks(page) {
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.setDefaultTimeout(3500);
  await page.addInitScript(() => {
    const hooks = {},
      listeners = {};
    let n = 0;
    const settings = {
      capture: true,
      retentionDays: 30,
      autoPaste: true,
      desktopDoubleClick: false,
      desktopRestoreClipboard: true,
      alwaysOnTop: false,
      recentUse: false,
      shortcut: "Super+Shift+V",
      mouseShortcut: "",
      placement: "cursor",
      cardSource: true,
      cardTime: true,
      cardKind: true,
      cardPin: true,
      cardCurrent: true,
      cardAi: true,
      cardDetails: true,
      ocr: true,
      ocrLanguage: /Windows/.test(navigator.userAgent) ? "chi_sim+eng" : "eng",
      sharing: true,
      shareMinutes: 15,
      sharePort: 0,
      shareQr: true,
      shareCopy: true,
      shareExternal: false,
      model: {
        enabled: true,
        url: "http://127.0.0.1:11434/v1",
        model: "test-model",
        cloudConsent: false,
        allowSearch: false,
        sendImages: false,
      },
    };
    const params = new URLSearchParams(location.search);
    if (params.has("copy-only")) settings.autoPaste = false;
    const pins = new Set();
    const saved = new Set();
    const desktop = params.get("pane") === "desktop-pin";
    const label = desktop ? "desktop-pin-2" : (params.get("pane") ?? "main");
    let credentialError = params.has("locked") ? "PRIVATE_VAULT_ERROR" : null;
    if (credentialError || params.has("no-key"))
      Object.assign(settings.model, { enabled: false, url: "https://model.invalid/v1" });
    const clip = (id) => ({
      id,
      category: 0,
      kind:
        id === 1 ? "html" : params.has("drop") && id === 4 ? "file" : params.has("drop") && id === 5 ? "image" : "text",
      title: null,
      preview: id === 1 ? "周五下午两点，讨论新版本的发布计划。" : "项目记录 " + id,
      capturedAt: Date.now() - id * 60000,
      pinned: false,
      current: id === 1,
      source: "备忘录",
      sourceId: "com.example.Notes",
      aiCategory: "工作",
      caption: "26 字符",
    });
    window.calls = [];
    window.emit = (name, payload) => {
      for (const fn of listeners[name] || []) fn({ payload });
    };
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label }, currentWebview: { label } },
      transformCallback(fn) {
        hooks[++n] = fn;
        return n;
      },
      async invoke(name, args = {}) {
        window.calls.push([name, args]);
        switch (name) {
          case "plugin:event|listen":
            (listeners[args.event] ??= []).push(hooks[args.handler]);
            return n;
          case "plugin:app|version":
            return "1.0.3";
          case "sources":
            return (
              window.fixtureSources ?? [
                ["com.example.Notes", "备忘录"],
                ["微信", "微信"],
                ["com.tencent.xinWeChat", "微信"],
                ["com.apple.finder", "访达"],
                ["访达", " 访达 "],
                ["com.alibaba.DingTalkMac", "钉钉"],
                ["com.example.long", "应用名称非常长的笔记工具 Extended Edition"],
                ...Array.from({ length: 150 }, (_, i) => [`app.${i}`, `应用 ${i}`]),
              ]
            );
          case "ai_categories":
            return ["工作", "笔记"];
          case "autostart_enabled":
            return window.autostart ?? true;
          case "set_autostart":
            if (window.rejectAutostart || (args.enabled && params.has("fail-rollback"))) throw "无法更改开机启动设置，请检查系统登录项权限";
            window.autostart = args.enabled;
            return args.enabled;
          case "check_shortcut":
            if (args.kind === "mouse" && args.value === "Mouse2") throw "中键已用于钉住和回收卡片";
            return;
          case "finish_guide":
            window.finished = true;
            return;
          case "snapshot":
            return {
              settings,
              guidePending: params.has("first-run") && !window.finished,
              categories: [
                { id: 0, name: "历史", icon: "history" },
                { id: 1, name: "开发", icon: "auto" },
                { id: 2, name: "收藏", icon: "star" },
                ...(params.has("drop")
                  ? Array.from({ length: 28 }, (_, i) => ({ id: i + 3, name: "分类 " + (i + 3), icon: "folder" }))
                  : []),
              ],
              desktopPins: [...pins],
              accessibility: true,
              smart: {
                ocr: "正在识别",
                ocrDone: 7,
                ocrTotal: 10,
                model: "已完成",
                modelDone: 9,
                modelTotal: 9,
                retryAt: null,
              },
              hasApiKey: !credentialError && !params.has("no-key"),
              captureError: null,
              shortcutError: null,
              credentialError,
              appending: false,
              appendId: null,
              appendUntil: null,
              wayland: false,
            };
          case "recover_credential":
            if (args.interactive && window.denyRecovery) throw "PRIVATE_VAULT_ERROR";
            if (args.interactive || window.unlocked) credentialError = null;
            return !credentialError;
          case "plugin:dialog|open":
            return window.backupPath;
          case "backup_import":
            settings.retentionDays = 45;
            return [3, 1];
          case "plugin:dialog|message":
            return args.buttons.OkCancelCustom[window.confirmDialog ? 0 : 1];
          case "plugin:menu|new":
            window.pinMenu = args.options.items;
            return [++n, "test-menu"];
          case "desktop_pin_context":
            return {
              categories: [
                { id: 0, name: "历史" },
                { id: 1, name: "开发", icon: "auto" },
                { id: 2, name: "收藏", icon: "star" },
              ],
              appendId: window.appendId ?? null,
            };
          case "save_settings":
            if (params.has("fail-save")) throw "写入失败";
            if (params.has("fail-first") && !window.failFirst) {
              return new Promise((_, reject) => {
                window.failFirst = () => reject("第一次写入失败");
              });
            }
            Object.assign(settings, args.settings);
            window.emit("settings-changed", settings);
            return;
          case "list": {
            const filter = args.filter;
            if (params.has("cross")) {
              const clips = [1, 2, 3, 4, 5].map((id) => ({
                ...clip(id), id: id + filter.category * 100, category: filter.category,
              }));
              return {
                clips: clips.filter((c) => (!filter.kind || c.kind === filter.kind) && !window.removed?.includes(c.id)),
                more: false,
              };
            }
            if (filter.sourceIds?.includes("微信")) {
              const entries = [
                ["com.tencent.xinWeChat", "微信", "新版记录"],
                ["微信", "微信", "旧版记录"],
                ["com.apple.finder", "访达", "来自访达的记录"],
                ["访达", "访达", "来自访达的旧记录"],
                [null, null, "未知来源的记录"],
              ];
              return {
                clips: entries
                  .filter(([id]) => (id ? filter.sourceIds.includes(id) : filter.includeUnknown))
                  .map(([sourceId, source, preview], i) => ({ ...clip(501 + i), source, sourceId, preview })),
                more: false,
              };
            }
            if (filter.query === "慢查询") await new Promise((r) => setTimeout(r, 420));
            if (location.search === "?growing") {
              const total = window.fixtureCount ?? 1;
              const length = Math.min(total, filter.limit ?? 50);
              return { clips: Array.from({ length }, (_, i) => clip(i + 1)), more: length < total };
            }
            const length = filter.query ? 1 : filter.limit || 100;
            return {
              clips: Array.from({ length }, (_, i) => clip(i + 1 + filter.offset + (filter.query ? 400 : 0))),
              more: !filter.query && filter.offset + length < 200,
            };
          }
          case "share_network":
            return "192.168.0.20";
          case "share_port":
            return [args.port, true];
          case "app_icon":
            return new ArrayBuffer(0);
          case "share_list":
            return [];
          case "model_related":
            return args.query ? ["记录"] : [];
          case "pin_to_desktop":
            pins.add(args.id);
            window.emit("desktop-pins-changed", [...pins]);
            return;
          case "recall_desktop_pins":
            pins.clear();
            window.emit("desktop-pins-changed", []);
            return;
          case "paste_desktop_pin":
            return "已回贴";
          case "close_desktop_pin":
            pins.delete(args.id ?? 2);
            window.emit("desktop-pins-changed", [...pins]);
            return;
          case "desktop_pin_selection": {
            const current = window.pinSelection ?? [];
            if (args.action === "get") return current;
            window.pinSelection = args.action === "clear" ? [] : current.includes(2)
              ? current.filter((id) => id !== 2) : [...current, 2];
            window.emit("desktop-pin-selection", window.pinSelection);
            return window.pinSelection;
          }
          case "desktop_pin_view":
            return { clip: { ...clip(2), ...window.pinContent }, settings };
          case "file_preview":
            return { kind: "text", text: "测试文件正文" };
          case "clip_image":
            const canvas = document.createElement("canvas");
            canvas.getContext("2d").fillStyle = "#16b54d";
            canvas.getContext("2d").fillRect(0, 0, canvas.width, canvas.height);
            const data = await new Promise((resolve) => canvas.toBlob(resolve));
            return data.arrayBuffer();
          case "clip_copy":
          case "copy_selection":
            return "已复制";
          case "existing_selection":
            return args.ids.filter((id) => !window.removed?.includes(id));
          case "selection_action":
            if (args.action !== "category") return args.ids.length;
            let inserted = 0;
            for (const id of args.ids) {
              const key = id + "/" + args.category;
              if (saved.has(key)) continue;
              saved.add(key);
              inserted++;
            }
            return inserted;
          case "paste_selection":
            if (window.rejectPaste) throw "回贴目标已改变";
            return new Promise((resolve) => {
              window.finishPaste = () => resolve("已回贴");
            });
          case "clip_action":
            if (args.action === "category") {
              if (window.rejectSave) throw "找不到片段";
              const key = args.id + "/" + args.category;
              if (saved.has(key)) return null;
              saved.add(key);
            }
            return args.id;
          case "start_drag":
            if (window.delayReady) window.releasePreview = args.onReady.onmessage;
            else args.onReady.onmessage();
            return new Promise((resolve) => {
              window.endNativeDrag = resolve;
            });
          case "detail":
            return { clip: clip(args.id), text: "正文".repeat(500), html: "<b>完整内容</b>" };
          case "accessibility_granted":
            return true;
          default:
            return null;
        }
      },
    };
  });
  const q = (s) => page.locator(s);
  const count = (cmd) => page.evaluate((cmd) => window.calls.filter(([name]) => name === cmd).length, cmd);
  const last = (cmd) => page.evaluate((cmd) => window.calls.filter(([name]) => name === cmd).at(-1)?.[1], cmd);
  const shot = async (name) => {
    if (process.env.GGGCLIP_SCREENSHOTS)
      await page.screenshot({ path: process.env.GGGCLIP_SCREENSHOTS + "/" + name + ".png" });
  };
  const multiModifier = await page.evaluate(() => (/Mac/.test(navigator.userAgent) ? "Meta" : "Control"));
  const pick = async (id) => {
    const card = q(`#clip-${id}`);
    // On macOS the browser converts Ctrl-click into a context click,
    // even with a Windows user agent. Replay the Windows pointer sequence.
    if (process.platform === "darwin" && multiModifier === "Control") {
      const event = { button: 0, ctrlKey: true, isPrimary: true, pointerType: "mouse", pointerId: 1 };
      await card.dispatchEvent("pointerdown", { ...event, buttons: 1 });
      await card.dispatchEvent("pointerup", event);
      await card.dispatchEvent("click", { ...event, detail: 1 });
    } else await card.click({ modifiers: [multiModifier] });
  };
  if (process.argv.includes("--diagnose")) {
    await diagnose(page, q, pick, last, errors);
    assert.deepEqual(errors, []);
    return;
  }
  if (process.argv.includes("--guide")) {
    await guideChecks(page, q, count, last, shot);
    assert.deepEqual(errors, []);
    console.log("First-run and help demos passed.");
    return;
  }
  const cardLayout = (node) => {
    const bounds = node.getBoundingClientRect();
    return [
      node,
      ...node.querySelectorAll(".card-head,.card-meta,.card-body,.card-text,.card-foot,.source-app,.card-detail"),
    ].map((el) => {
      const { x, y, width, height } = el.getBoundingClientRect();
      const { fontSize, color, backgroundColor, borderRadius, padding } = getComputedStyle(el);
      return [
        el.textContent,
        x - bounds.x,
        y - bounds.y,
        width,
        height,
        fontSize,
        color,
        backgroundColor,
        borderRadius,
        padding,
      ];
    });
  };

  // An actual Chromium gesture, with the same draggable card and the live
  // buttons used by the panel. Moving between children must not flicker.
  await page.goto(base + "?drop");
  await q("#clip-2").waitFor();
  const center = (selector) =>
    q(selector).evaluate((el) => {
      const rect = el.getBoundingClientRect();
      return [Math.round(rect.left + rect.width / 2), Math.round(rect.top + rect.height / 2)];
    });
  const to = async (selector) => page.mouse.move(...(await center(selector)), { steps: 5 });
  const dragLayout = await q("#clip-2").evaluate(cardLayout);
  await to("#clip-2");
  await page.mouse.down();
  await page.mouse.move(245, 307, { steps: 8 });
  assert.deepEqual(await q(".drag-card").evaluate(cardLayout), dragLayout);
  await shot("whole-card");
  // Cross the rail without hitting a valid destination, as when moving
  // from History to the first folder. Probe paint order separately from
  // hit testing: the entire preview is intentionally pointer-transparent.
  const [historyX, historyY] = await center('[data-scope="0"]');
  const edge = await q("#categories").evaluate((el) => el.getBoundingClientRect().bottom);
  // On the way out through the toolbar the preview can overlap the
  // rail. Even there the rail must never paint over the card.
  await page.mouse.move(145, 24);
  const paintsAboveRail = await q(".drag-card").evaluate((card, y) => {
    const { left, right } = card.getBoundingClientRect();
    card.inert = false;
    card.style.pointerEvents = "auto";
    const top = document.elementFromPoint((left + right) / 2, y);
    card.style.removeProperty("pointer-events");
    card.inert = true;
    return card.contains(top);
  }, historyY);
  assert.equal(paintsAboveRail, true, "category rail must never slice through the lifted card");
  await shot("card-crossing-rail");
  for (const [x, y] of [
    [145, edge + 11],
    [historyX, historyY],
  ]) {
    await page.mouse.move(x, y);
    const bounds = await q(".drag-card").boundingBox();
    assert.ok(bounds.y >= edge + 6, "card clears rail even before shrinking");
    assert.ok(bounds.x >= 6 && bounds.x + bounds.width <= 558, "card stays inside the panel at the first tab");
  }
  assert.equal(await q(".drag-card.compact,.drag-target").count(), 0);
  assert.equal(
    await page.evaluate(
      ([x, y]) => document.elementFromPoint(x, y).closest("[data-scope]")?.dataset.scope,
      [historyX, historyY]
    ),
    "0"
  );
  await shot("card-over-history");
  await to('[data-scope="1"] .category-icon');
  await to('[data-scope="1"] span:last-child');
  await q('[data-category="1"].drag-target').waitFor();
  assert.equal(await q(".drag-source").count(), 1);
  await to('[data-scope="2"]');
  await q('[data-category="2"].drag-target').waitFor();
  assert.equal(await q(".drag-target").count(), 1);
  const checkCompact = async (nextToMenu = false) => {
    await page.waitForFunction((nextToMenu) => {
      const node = document.querySelector(".drag-card.compact");
      if (!node) return false;
      const card = node.getBoundingClientRect();
      const rail = document.querySelector("#categories").getBoundingClientRect();
      const menu = document.querySelector(".category-drop-menu")?.getBoundingClientRect();
      return (
        card.top >= rail.bottom + 6 &&
        card.width <= node.offsetWidth * 0.51 &&
        card.width > 40 &&
        card.left >= 6 &&
        card.right < innerWidth - 6 &&
        (!nextToMenu || card.right <= menu.left - 6)
      );
    }, nextToMenu);
    assert.ok(await q(".drag-card .card-head").isVisible());
    assert.ok(await q(".drag-card .card-foot").isVisible());
  };
  await checkCompact();
  await shot("category-target");
  await page.mouse.up();
  await page.waitForFunction(() =>
    document.querySelector(".category-notice")?.textContent.includes("已保存到「收藏」")
  );
  assert.equal(await count("clip_action"), 1);
  assert.deepEqual(await last("clip_action"), { id: 2, action: "category", category: 2 });
  assert.equal(await q(".drag-target,.drag-source").count(), 0);
  assert.equal(await q('[data-scope="0"]').getAttribute("aria-current"), "page");
  await page.waitForTimeout(170);
  await shot("category-saved");
  await q("#clip-2").dragTo(q('[data-scope="2"]'));
  await page.waitForFunction(() => document.querySelector(".category-notice")?.textContent.includes("已有此片段"));
  assert.equal(await q(".category-saved").count(), 0);
  assert.equal(await count("clip_action"), 2);

  const startDrag = async (id) => {
    const [x, y] = await center("#clip-" + id);
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 8, y);
  };
  const checkExport = async (id) => {
    await page.waitForFunction((id) => window.calls.some(([cmd, args]) => cmd === "start_drag" && args.id === id), id);
    const { preview, ids } = await last("start_drag");
    const { width, height } = await q("#clip-" + id).boundingBox();
    const extra = ids?.length > 1 ? 14 + Math.min(2, ids.length - 1) * 6 : 0;
    assert.equal(preview.width, width + extra);
    assert.equal(preview.height, height + extra);
    if (process.env.GGGCLIP_SCREENSHOTS)
      writeFileSync(process.env.GGGCLIP_SCREENSHOTS + "/export-" + id + ".png", Buffer.from(preview.png, "base64"));
    const ok = await page.evaluate(
      async ({ png, width, height, extra }) => {
        const image = new Image();
        image.src = "data:image/png;base64," + png;
        await image.decode();
        const scale = /Mac/.test(navigator.userAgent) ? 2 : /Windows/.test(navigator.userAgent) ? devicePixelRatio : 1;
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d");
        ctx.drawImage(image, 0, 0, width, height);
        const ink = (y) => ctx.getImageData(10, y, width - 20, 21).data.some((v, i) => i % 4 === 0 && v < 180);
        return [
          image.width === Math.round(width * scale) && image.height === Math.round(height * scale),
          ctx.getImageData(0, 0, 1, 1).data[3] === 0,
          ctx.getImageData(9, 9, 1, 1).data[3] === 255,
          ink(extra ? 21 : 7),
          ink(extra ? 42 : 28),
          ink(height - extra - 26 + (extra ? 14 : 0)),
          !extra || ctx.getImageData(11, 20, 1, 1).data[1] < 75,
          !extra || ctx.getImageData(width / 2, height - 3, 1, 1).data[3] === 255,
        ];
      },
      { ...preview, extra }
    );
    assert.deepEqual(
      ok,
      [true, true, true, true, true, true, true, true],
      "full-size rounded card with header, body and source"
    );
    return preview;
  };
  // A drag that leaves the panel and returns can deliver its native
  // category drop just after the system reports completion.
  const native = async (selector, type, paths = []) =>
    q(selector).evaluate(
      (node, [type, paths]) => {
        const rect = node.getBoundingClientRect();
        const scale = /Windows/.test(navigator.userAgent) ? devicePixelRatio : 1;
        window.emit("tauri://drag-" + type, {
          paths,
          position: {
            x: Math.round((rect.left + rect.width / 2) * scale),
            y: Math.round((rect.top + rect.height / 2) * scale),
          },
        });
      },
      [type, paths]
    );
  await page.evaluate(() => Object.defineProperty(window, "devicePixelRatio", { value: 2, configurable: true }));
  await startDrag(1);
  await page.mouse.move(-8, 165, { steps: 4 });
  await checkExport(1);
  await page.mouse.up();
  await native('[data-scope="0"]', "over");
  assert.equal(await q(".drag-target").count(), 0);
  await native('[data-scope="1"]', "over");
  assert.equal(await q('[data-category="1"].drag-target').count(), 1);
  await page.evaluate(() => window.endNativeDrag());
  await native('[data-scope="1"]', "drop");
  assert.deepEqual(await last("clip_action"), { id: 1, action: "category", category: 1 });
  assert.equal(await count("clip_action"), 3);
  await native('[data-scope="1"]', "drop");
  assert.equal(await count("clip_action"), 3);
  await startDrag(3);
  await to("#category-more-trigger");
  const menu = ".category-drop-menu .choice-list";
  await q(menu).waitFor();

  await to(menu + ' [data-category="9"]');
  await q(menu + " .drag-target").waitFor();
  await checkCompact(true);
  await shot("category-more");
  await page.mouse.up();
  assert.deepEqual(await last("clip_action"), { id: 3, action: "category", category: 9 });
  assert.equal(await q(".category-drop-menu").count(), 0);
  assert.equal(await q(".category-notice span").textContent(), "已保存到「分类 9」");
  await startDrag(3);
  await to("#category-more-trigger");
  const box = await q(menu).boundingBox();
  await page.mouse.move(box.x + 24, box.y + box.height - 9, { steps: 8 });
  await page.waitForFunction(() => document.querySelector(".category-drop-menu .choice-list").scrollTop > 25);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  assert.equal(await q(".drag-target,.drag-source,.category-drop-menu").count(), 0);
  await native('[data-scope="2"]', "drop");
  assert.equal(await count("clip_action"), 4);
  // On a narrow panel the available space beside More can be less than
  // half a card. No part of the miniature should cross the menu's edge.
  // The overflow boundary depends on the host's fonts and glyph widths.
  const wideOptions = await q("#category-more option").count();
  await page.setViewportSize({ width: 360, height: 660 });
  await page.waitForFunction(n => document.querySelectorAll("#category-more option").length > n, wideOptions);
  await startDrag(3);
  await to("#category-more-trigger");
  await to(menu + ' [data-category="9"]');
  await checkCompact(true);
  await shot("category-narrow");
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await page.setViewportSize({ width: 564, height: 660 });
  await page.waitForFunction(n => document.querySelectorAll("#category-more option").length === n, wideOptions);
  // A local drag uses the entire rendered card, including a loaded file
  // preview, and keeps its original grab offset down to the CSS pixel.
  const file = q("#clip-4");
  const fileBox = await file.boundingBox();
  const fileLayout = await file.evaluate(cardLayout);
  await page.mouse.move(fileBox.x + 35, fileBox.y + 19);
  await page.mouse.down();
  await page.mouse.move(fileBox.x + 37, fileBox.y + 20);
  assert.equal(await q(".drag-card").count(), 0);
  await page.mouse.move(253, 220, { steps: 6 });
  const floating = q(".drag-card");
  assert.deepEqual(await floating.evaluate(cardLayout), fileLayout);
  assert.deepEqual(await floating.boundingBox(), { x: 218, y: 201, width: fileBox.width, height: fileBox.height });
  assert.equal(await floating.locator("[data-clip]").count(), 0);
  await shot("whole-file-card");
  await to('[data-scope="1"]');
  await checkCompact();
  await page.mouse.move(253, 220, { steps: 5 });
  await page.waitForFunction(
    () =>
      document.querySelector(".drag-card").getBoundingClientRect().width ===
      document.querySelector("#clip-4").getBoundingClientRect().width
  );
  assert.deepEqual(await floating.evaluate(cardLayout), fileLayout);
  assert.deepEqual(await floating.boundingBox(), { x: 218, y: 201, width: fileBox.width, height: fileBox.height });
  await to('[data-scope="1"]');
  await page.mouse.up();
  assert.equal(await floating.count(), 0);
  assert.equal(await count("start_drag"), 1);
  assert.equal(await count("dropped_files"), 0);
  assert.deepEqual(await last("clip_action"), { id: 4, action: "category", category: 1 });
  await q("#clip-5 img.card-image.loaded").waitFor();
  await to("#clip-5");
  await page.mouse.down();
  await page.mouse.move(187, 280, { steps: 5 });
  assert.equal(await floating.locator(".card-image.loaded").count(), 1);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  assert.equal(await q(".drag-source,.drag-card,.drag-target").count(), 0);
  assert.equal(await count("clip_action"), 5);
  assert.equal(await count("clip_copy"), 0);
  assert.equal(await count("start_drag"), 1);
  // Carrying a card across the top or the side is an export path.
  // Moving past a category without hovering must not shrink the card.
  const railBottom = await q("#categories").evaluate((el) => el.getBoundingClientRect().bottom);
  const gripY = fileBox.height - 6;
  await page.mouse.move(fileBox.x + 32, fileBox.y + gripY);
  await page.mouse.down();
  await page.mouse.move(253, railBottom + gripY + 4, { steps: 6 });
  await page.waitForTimeout(120);
  assert.equal((await floating.boundingBox()).width, fileBox.width);
  await page.mouse.move(253, 24, { steps: 4 });
  await page.waitForTimeout(155);
  assert.equal(await q(".drag-card.compact").count(), 0);
  assert.equal((await floating.boundingBox()).width, fileBox.width);
  await page.mouse.up();
  assert.equal(await q(".drag-card,.drag-target").count(), 0);
  assert.equal(await count("clip_action"), 5);
  // Start partway down history. Dragging up across filters must not
  // select their text, scroll the grid or change the width of any card.
  const scroll = () => q("#history").evaluate((node) => node.scrollTop);
  const historyTop = await q("#history").evaluate((node) => node.getBoundingClientRect().top);
  await q("#history").evaluate((node) => (node.scrollTop = 268));
  await q("#clip-8").waitFor();
  const before = await q("#clip-8").boundingBox();
  await startDrag(8);
  await page.mouse.move(215, historyTop + 1, { steps: 8 });
  await page.mouse.wheel(0, -110);
  await page.waitForTimeout(150);
  await to('[data-scope="1"]');
  await checkCompact();
  await page.waitForTimeout(180);
  assert.equal(await scroll(), 268);
  assert.equal(await page.evaluate(() => getSelection().toString()), "");
  assert.deepEqual(await q("#clip-8").boundingBox(), before);
  await shot("no-selection");
  await page.keyboard.press("Escape");
  await page.mouse.up();
  assert.equal(await scroll(), 268);
  await page.mouse.move(155, 300);
  await page.mouse.wheel(0, -450);
  await page.waitForFunction(() => document.querySelector("#history").scrollTop === 0);
  // Export a loaded image after crossing the category rail. The system
  // must receive its original size and the actual fixture thumbnail.
  await startDrag(5);
  await to('[data-scope="1"]');
  await checkCompact();
  await page.mouse.move(115, -4, { steps: 4 });
  const exportedImage = await checkExport(5);
  const centerPixel = await page.evaluate(async (png) => {
    const image = new Image();
    image.src = "data:image/png;base64," + png;
    await image.decode();
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    ctx.drawImage(image, 0, 0, 100, 100);
    return Array.from(ctx.getImageData(50, 50, 1, 1).data);
  }, exportedImage.png);
  assert.deepEqual(centerPixel, [22, 181, 77, 255]);
  await page.mouse.up();
  await page.evaluate(() => window.endNativeDrag());
  await q(".drag-source").waitFor({ state: "detached" });
  // A file handed off at the edge keeps the original off-centre grip.
  await page.mouse.move(fileBox.x + 35, fileBox.y + 19);
  await page.mouse.down();
  await page.evaluate(() => {
    window.delayReady = true;
  });
  await page.mouse.move(570, 290, { steps: 5 });
  const exportedFile = await checkExport(4);
  assert.deepEqual([exportedFile.offsetX, exportedFile.offsetY], [35, 19]);
  assert.equal((await floating.boundingBox()).width, fileBox.width);
  await page.evaluate(() => {
    window.releasePreview();
    window.delayReady = false;
  });
  await page.mouse.up();
  assert.equal(await count("start_drag"), 3);
  assert.equal(await floating.count(), 0);
  await native("#clip-2", "drop", ["/mock/file.txt"]);
  assert.equal(await count("dropped_files"), 0);
  await native("#clip-2", "drop", ["/mock/external.txt"]);
  assert.deepEqual(await last("dropped_files"), { paths: ["/mock/external.txt"] });
  assert.equal(await count("clip_action"), 5);
  if (await page.evaluate(() => /Mac/.test(navigator.userAgent))) {
    // WKWebView receives no mouseUp while AppKit is responsible for the
    // external drop. It reports the next press as a changed button in a
    // pointermove. A late completion must not tear down the new gesture.
    for (const id of [2, 3, 2]) {
      await q("#clip-" + id).evaluate((el) => {
        const r = el.getBoundingClientRect();
        const send = (button, x) =>
          el.dispatchEvent(
            new PointerEvent("pointermove", {
              bubbles: true,
              pointerType: "mouse",
              pointerId: 1,
              isPrimary: true,
              clientX: x,
              clientY: r.top + 35,
              button,
              buttons: 1,
            })
          );
        send(-1, r.left + 20);
        if (document.querySelector(".drag-card")) throw Error("motion alone must not start dragging");
        send(0, r.left + 20);
        send(-1, r.left + 45);
        window.endNativeDrag();
      });
      assert.equal(await q("#clip-" + id + ".drag-source").count(), 1);
      const before = await count("start_drag");
      await q("#clip-" + id).evaluate((el) =>
        el.dispatchEvent(
          new PointerEvent("pointermove", {
            bubbles: true,
            pointerType: "mouse",
            pointerId: 1,
            isPrimary: true,
            clientX: 570,
            clientY: 195,
            button: -1,
            buttons: 1,
          })
        )
      );
      await page.waitForFunction(
        (before) => window.calls.filter(([name]) => name === "start_drag").length > before,
        before
      );
      assert.equal((await last("start_drag")).id, id);
      assert.equal(await count("start_drag"), before + 1);
    }
    await page.evaluate(() => window.endNativeDrag());
    await q(".drag-source").waitFor({ state: "detached" });
  }
  // Do not trust foreign drag payloads or give success feedback before an
  // actual write. A failed copy leaves the source in place.
  await q('[data-scope="1"]').evaluate((el) => {
    const data = new DataTransfer();
    data.setData("application/x-gggclip", "2");
    el.dispatchEvent(new DragEvent("drop", { bubbles: true, dataTransfer: data }));
    window.rejectSave = true;
  });
  assert.equal(await count("clip_action"), 5);
  await startDrag(2);
  await to('[data-scope="1"]');
  await page.mouse.up();
  await q("#toast.error:not(.hidden)").waitFor();
  assert.equal(await q("#toast").textContent(), "找不到片段");
  assert.equal(await q(".category-saved,.category-notice,.drag-source,.drag-target").count(), 0);
  assert.ok(await q("#clip-2").isVisible());
  // Cancelling mousedown selection must not swallow the next ordinary
  // click or cause drag release to paste the clip.
  await q("#clip-3 .card-text").click();
  assert.ok(await q("#clip-3.selected").isVisible());
  assert.equal(await count("clip_copy"), 0);
  await q("#clip-3 .card-text").dblclick();
  assert.deepEqual(await last("clip_copy"), { id: 3, paste: true });
  assert.equal(await count("clip_copy"), 1);
  // Explicit selections retain click order, including an ordinary click
  // followed by Cmd/Ctrl-click. The initial keyboard cursor is not a pick.
  await page.goto(base + "?drop");
  await q("#clip-1").waitFor();
  await pick(2);
  assert.equal(await q(".cards .selected").count(), 1);
  assert.ok(await q("#clear-selection").isVisible());
  assert.ok(await q("#clip-2.selected").isVisible());
  await q("#clip-3").click();
  await pick(1);
  await pick(2);
  await pick(1);
  await pick(1);
  assert.deepEqual(await q(".cards .selection-order").allTextContents(), ["3", "2", "1"]);
  assert.equal(await q("#count").textContent(), "已选 3 条");
  assert.equal(await q("#paste-selection").count(), 0);
  assert.equal(await q("#key-hints").textContent(), "按选择顺序拖出");
  await shot("multi-selection");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  // Start at the middle item with no modifier pressed. No synthetic
  // copy or single-item operation should run on release.
  await startDrag(2);
  assert.equal(await q(".drag-count").getAttribute("aria-label"), "3");
  assert.equal((await q(".drag-count").boundingBox()).height, 40);
  assert.equal(await q(".drag-sheet").count(), 2);
  await q(".drag-grip").evaluate(async (grip) => {
    const animations = grip.getAnimations({ subtree: true });
    if (!animations.length) throw new Error("missing card stacking animation");
    await Promise.all(animations.map((animation) => animation.finished));
  });
  const front = await q(".drag-card").boundingBox();
  const back = await q(".drag-sheet").first().boundingBox();
  assert.equal(back.x - front.x, 12);
  assert.equal(back.y - front.y, 12);
  await shot("drag-stack");
  await page.mouse.move(-5, 220, { steps: 6 });
  await checkExport(2);
  assert.deepEqual((await last("start_drag")).ids, [3, 2, 1]);
  await page.mouse.up();
  await page.evaluate(() => window.endNativeDrag());
  await q(".drag-source").waitFor({ state: "detached" });
  assert.equal(await count("clip_copy"), 0);
  assert.equal(await q(".cards .selected").count(), 3);
  // All cards go to a category in a single operation, in click order.
  await q("#clip-3").dragTo(q('[data-scope="1"]'));
  await q(".category-notice").waitFor();
  assert.deepEqual(await last("selection_action"), { ids: [3, 2, 1], action: "category", category: 1 });
  assert.match(await q(".category-notice").textContent(), /新增 3 条/);
  await pick(5);
  await pick(4);
  const mixed = [3, 2, 1, 5, 4];
  await startDrag(3);
  await page.mouse.move(-6, 225, { steps: 6 });
  await checkExport(3);
  assert.deepEqual((await last("start_drag")).ids, mixed);
  await page.mouse.up();
  await page.evaluate(() => window.endNativeDrag(false));
  await q(".drag-source").waitFor({ state: "detached" });
  assert.equal(await q("#toast").isVisible(), false);
  assert.equal(await count("paste_selection"), 0);

  // Cancelled drags stay silent. The optional keyboard action must never
  // fire while Enter is still down and repeating.
  await page.keyboard.press("Shift+Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  assert.equal(await count("paste_selection"), 0);
  await page.keyboard.up("Enter");
  assert.deepEqual(await last("paste_selection"), { ids: mixed, automatic: true });
  await page.keyboard.press("Enter");
  assert.equal(await count("paste_selection"), 1);
  await page.evaluate(() => window.finishPaste());
  assert.equal(await q("#toast").textContent(), "已回贴");
  assert.equal(await q("#count").textContent(), "已选 5 条");
  assert.equal(await count("clip_copy"), 0);
  await page.evaluate(() => { window.rejectPaste = true; });
  await page.keyboard.press("Enter");
  assert.equal(await count("paste_selection"), 2);
  assert.deepEqual(await last("paste_selection"), { ids: mixed, automatic: true });
  assert.equal(await q("#toast.error").textContent(), "回贴目标已改变");
  await page.keyboard.press("Escape");
  assert.equal(await q(".cards .selected").count(), 1);
  assert.equal(await q("#clear-selection").isVisible(), false);
  await q("#clip-2").click();
  await pick(1);
  await q("#clip-3").click();
  assert.equal(await q(".cards .selected").count(), 1);
  await pick(1);
  // A virtualized row may not be mounted during the next selection.
  await q("#history").evaluate((el) => (el.scrollTop = el.scrollHeight));
  await q("#clip-100").waitFor();
  await q("#clip-1").waitFor({ state: "detached" });
  await pick(100);
  assert.equal(await q("#clip-100 .selection-order").textContent(), "3");
  await startDrag(100);
  await page.mouse.move(-6, 225, { steps: 6 });
  await checkExport(100);
  assert.deepEqual((await last("start_drag")).ids, [3, 1, 100]);
  await page.mouse.up();
  await page.evaluate(() => window.endNativeDrag());
  await q(".drag-source").waitFor({ state: "detached" });
  await q("#history").evaluate((el) => (el.scrollTop = 0));
  await q("#clip-3 .selection-order").waitFor();
  assert.equal(await q("#clip-3 .selection-order").textContent(), "1");
  await q('[data-type="text"]').click();
  assert.deepEqual(await last("existing_selection"), { ids: [3, 1, 100] });
  assert.equal(await q("#count").textContent(), "已选 3 条");
  await q("#clear-selection").click();
  assert.equal(await q(".cards .selected").count(), 1);

  // Right-clicking any member acts on the ordered group, including files
  // and images. Desktop actions must leave unselected pins untouched.
  await page.goto(base + "?drop");
  await q("#clip-6").click({ button: "middle" });
  await q("#clip-2").click();
  await pick(5);
  await pick(4);
  const rightClick = (id) => q("#clip-" + id).click({ button: "right" });
  const menuItem = (name) => page.getByRole("menuitem", { name });
  await rightClick(5);
  assert.deepEqual(await q(".cards .selection-order").allTextContents(), ["1", "3", "2"]);
  assert.ok(await menuItem("已选 3 条").isDisabled());
  await shot("multi-menu");
  await menuItem("粘贴").click();
  assert.deepEqual(await last("paste_selection"), { ids: [2, 5, 4] });
  await page.evaluate(() => window.finishPaste());
  await rightClick(4);
  await menuItem("粘贴").focus();
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  assert.equal(await count("paste_selection"), 1);
  await page.keyboard.up("Enter");
  assert.equal(await count("paste_selection"), 2);
  await page.evaluate(() => window.finishPaste());
  for (const [name, action] of [["置顶", "pin"], ["取消置顶", "unpin"]]) {
    await rightClick(2);
    await page.getByRole("menuitem", { name, exact: true }).click();
    const request = await last("selection_action");
    assert.deepEqual(request.ids, [2, 5, 4]);
    assert.equal(request.action, action);
  }
  await rightClick(2);
  await menuItem("将所选钉到桌面").click();
  assert.deepEqual(
    await page.evaluate(() => window.calls.filter(([cmd]) => cmd === "pin_to_desktop").map(([, a]) => a.id)),
    [6, 2, 5, 4]
  );
  await rightClick(4);
  assert.equal(await menuItem("将所选钉到桌面").count(), 0);
  await menuItem("回收所选桌面卡片").click();
  assert.deepEqual(
    await page.evaluate(() => window.calls.filter(([cmd]) => cmd === "close_desktop_pin").map(([, a]) => a.id)),
    [2, 5, 4]
  );
  assert.equal(await q("#recall-pins b").textContent(), "1");
  assert.ok(await q("#clip-6 .on-desktop").isVisible());
  await rightClick(1);
  assert.equal(await q(".cards .selected").count(), 1);
  assert.ok(await q("#clip-1.selected").isVisible());
  assert.equal(await menuItem("合并复制").count(), 0);
  await page.keyboard.press("Escape");
  await q('[data-scope="1"]').click();
  await q("#clip-3").click();
  await pick(1);
  await rightClick(3);
  await menuItem(/取消多选/).click();
  assert.equal(await q(".cards .selected").count(), 1);
  assert.equal(await q("#clear-selection").isVisible(), false);

  // A modifier click, even the first one, survives scope changes. A plain
  // click and the initial keyboard cursor do not become implicit picks.
  await page.goto(base + "?drop&cross");
  await q("#clip-1").click();
  await q('[data-type="image"]').click();
  await q("#clip-1").waitFor({ state: "detached" });
  await pick(5);
  assert.equal(await q("#count").textContent(), "已选 1 条");
  await q('[data-type="file"]').click();
  await q("#clip-4").waitFor();
  assert.equal(await q(".cards .selected").count(), 0);
  await pick(4);
  await q('[data-scope="1"]').click();
  await q("#clip-102").waitFor();
  assert.equal(await q("#count").textContent(), "已选 2 条");
  assert.equal(await q(".cards .selected").count(), 0);
  assert.ok(await q("#clear-selection").isVisible());
  await pick(102);
  assert.equal(await q("#clip-102 .selection-order").textContent(), "3");
  const ordered = [5, 4, 102];
  await page.keyboard.press(multiModifier + "+c");
  assert.deepEqual(await last("copy_selection"), { ids: ordered });
  assert.equal(await count("clip_copy"), 0);
  await rightClick(102);
  await menuItem("合并复制").click();
  assert.equal(await count("copy_selection"), 2);
  assert.deepEqual(await last("copy_selection"), { ids: ordered });
  await rightClick(102);
  await menuItem("将所选钉到桌面").click();
  assert.deepEqual(
    await page.evaluate(() => window.calls.filter(([cmd]) => cmd === "pin_to_desktop").map(([, a]) => a.id)),
    ordered
  );
  await q("#clip-102").dragTo(q('[data-scope="1"]'));
  assert.deepEqual(await last("selection_action"), { ids: ordered, action: "category", category: 1 });
  await rightClick(102);
  await menuItem("保存到分类").hover();
  await menuItem("收藏").click();
  assert.deepEqual(await last("selection_action"), { ids: ordered, action: "category", category: 2 });
  await rightClick(102);
  await menuItem("删除所选片段").click();
  assert.equal(await count("selection_action"), 2); // Canceled confirmation.
  await page.evaluate(() => {
    window.removed = [5];
    window.emit("history-changed");
  });
  await page.waitForFunction(() => document.querySelector("#count").textContent === "已选 2 条");
  assert.equal(await q("#clip-102 .selection-order").textContent(), "2");
  await q("#clip-102").press("Enter");
  assert.deepEqual(await last("paste_selection"), { ids: [4, 102], automatic: true });
  await page.evaluate(() => window.finishPaste());
  await q('[data-scope="2"]').click();
  await q("#clip-201").waitFor();
  await page.keyboard.press("Escape");
  assert.equal(await q("#clear-selection").isVisible(), false);
  assert.equal(await count("hide_panel"), 0);

  await page.goto(base + "?growing");
  await q("#clip-1").waitFor();
  await page.waitForFunction(() =>
    window.calls.some(([name, args]) => name === "plugin:event|listen" && args.event === "history-changed")
  );
  await page.evaluate(() => {
    window.fixtureCount = 3;
    window.emit("history-changed");
  });
  await q("#clip-3").waitFor();
  assert.equal(await q("#more").isVisible(), false);
  await page.goto(base);
  await q("#clip-1").waitFor();
  assert.ok((await q("#cards .card").count()) < 36);
  await shot("history");
  assert.equal(await q("#recall-pins").isVisible(), false);
  const modifiedMiddleClick = async (target) => {
    await page.evaluate(() => {
      window.addEventListener("mousedown", event => {
        window.blockedAutoScroll = event.button === 1 && event.shiftKey && event.defaultPrevented;
      }, { once: true });
    });
    await target.click({ button: "middle", modifiers: ["Shift"] });
    assert.equal(await page.evaluate(() => window.blockedAutoScroll), true, "Block browser autoscroll before the next click");
  };
  await modifiedMiddleClick(q("#clip-1 .card-text"));
  assert.equal(await count("pin_to_desktop"), 0);
  await q("#clip-1 .card-text").click({ button: "middle" });
  await q("#clip-1 .on-desktop").waitFor();
  const cardWidth = Math.round((await q("#clip-1").boundingBox()).width);
  assert.deepEqual(await last("pin_to_desktop"), { id: 1, width: cardWidth });
  assert.equal(await count("pin_to_desktop"), 1);
  await q("#clip-2").click({ button: "middle" });
  await q("#clip-1").click({ button: "middle" });
  assert.deepEqual(await last("close_desktop_pin"), { id: 1 });
  assert.equal(await q("#recall-pins b").textContent(), "1");
  assert.equal(await q("#clip-1 .on-desktop").count(), 0);
  await q("#clip-1").click({ button: "middle" });
  assert.equal(await q("#recall-pins b").textContent(), "2");
  assert.equal(await count("clip_action"), 0);
  assert.equal(await count("clip_copy"), 0);
  await q("#clip-3").click({ button: "right" });
  await page.getByRole("menuitem", { name: "钉到桌面" }).click();
  assert.deepEqual(await last("pin_to_desktop"), { id: 3, width: cardWidth });
  assert.equal(await q("#recall-pins b").textContent(), "3");
  const historyLayout = await q("#clip-2").evaluate(cardLayout);
  await shot("desktop-pins");
  await page.setViewportSize({ width: 360, height: 660 });
  assert.ok(await q("#recall-pins").isVisible());
  assert.ok(await q(".statusbar").evaluate((node) => node.scrollWidth <= node.clientWidth));
  await q("#clip-1").click();
  await pick(2);
  assert.ok(await q("#clear-selection").isVisible());
  assert.ok(await q("#key-hints").isVisible());
  assert.ok(await q(".statusbar").evaluate((node) => node.scrollWidth <= node.clientWidth));
  assert.ok(await q("#count").evaluate((node) => node.scrollWidth <= node.clientWidth));
  await shot("multi-selection-compact");
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 564, height: 660 });
  await q("#recall-pins").click();
  assert.equal(await q("#recall-pins").isVisible(), false);
  assert.equal(await count("recall_desktop_pins"), 1);
  assert.equal(await q("#cards .on-desktop").count(), 0);
  assert.equal(await count("clip_action"), 0);
  await page.goto(base);
  await q("#clip-1").waitFor();
  await q("#query").press("ArrowDown");
  await q("#query").press("Space");
  assert.deepEqual(await last("open_auxiliary"), { pane: "preview", item: 2 });
  await q("#query").fill("慢查询");
  await q("#query").press("Enter");
  // Events queued just before the result list became inert must also be ignored.
  await q("#clip-1").evaluate((el) => {
    for (const name of ["mousedown", "mouseup"]) {
      el.dispatchEvent(new MouseEvent(name, { bubbles: true, button: 1 }));
    }
  });
  assert.equal(await count("pin_to_desktop"), 0);
  assert.equal(await count("clip_copy"), 0);
  await page.waitForTimeout(195);
  await q("#query").fill("新查询");
  await q("#clip-401").waitFor();
  await page.waitForFunction(() =>
    window.calls.some(([cmd, args]) => cmd === "model_related" && args.query === "新查询")
  );
  await q("#query").press("Enter");
  assert.equal((await last("clip_copy")).id, 401);
  await q("#query").fill("");
  await q("#clip-1").waitFor();
  await startDrag(1);
  await page.mouse.move(-5, 220, { steps: 6 });
  await checkExport(1);
  await page.mouse.up();
  await page.evaluate(() => window.endNativeDrag());
  await q("#clip-1").click({ button: "right" });
  await page.getByRole("menuitem", { name: "保存到分类" }).hover();
  await shot("menu");
  await q(".nested-menu button").first().click();
  assert.equal((await last("clip_action")).category, 1);
  const source = q("#source-control");
  const sourceSearch = q("#source-search");
  const sourceOption = (id) => q(`[data-option="${id}"]`);
  const filterLayout = () =>
    page.evaluate(() =>
      [".filter-row", "#date-control", "#source-control", "#history"].map((selector) => {
        const { x, y, width, height } = document.querySelector(selector).getBoundingClientRect();
        return [x, y, width, height];
      })
    );
  const beforeSources = await filterLayout();
  const iconsBefore = await count("app_icon");
  await source.click();
  assert.equal(await q(".source-options .source-app").count(), 155);
  assert.equal(await q('.source-options [title="微信"]').count(), 1);
  assert.equal(await q('.source-options [title="访达"]').count(), 1);
  assert.ok(await sourceSearch.evaluate((el) => document.activeElement === el));
  await sourceSearch.fill("微信");
  assert.equal(await q(".source-options button:visible").count(), 1);
  await sourceOption("com.tencent.xinWeChat").click();
  assert.deepEqual((await last("list")).filter.sourceIds, ["微信", "com.tencent.xinWeChat"]);
  await q("#clip-502").waitFor();
  assert.deepEqual(await q("#cards .card-text").allTextContents(), ["新版记录", "旧版记录"]);
  assert.ok((await count("app_icon")) - iconsBefore < 25);
  await sourceSearch.fill("FiNdER");
  await sourceSearch.press("Enter");
  await q("#clip-504").waitFor();
  assert.deepEqual((await last("list")).filter.sourceIds, [
    "微信",
    "com.tencent.xinWeChat",
    "com.apple.finder",
    "访达",
  ]);
  assert.equal(await q("#query").inputValue(), "");
  assert.equal((await source.textContent()).trim(), "已选 2 项");
  await sourceSearch.fill("无此来源");
  assert.equal(await q(".source-filter .muted").textContent(), "没有匹配的来源");
  await q("#clear-source-search").click();
  assert.equal(await q(".source-options .chosen").count(), 2);
  await sourceOption("__unknown").click();
  await q("#clip-505").waitFor();
  assert.equal((await last("list")).filter.includeUnknown, true);
  assert.deepEqual(await filterLayout(), beforeSources);
  await shot("source-groups");
  await q(".source-done").click();
  assert.equal(await q("#context").isVisible(), false);
  await page.setViewportSize({ width: 360, height: 660 });
  const narrow = await filterLayout();
  await source.click();
  assert.equal(await q(".source-options button").first().getAttribute("title"), "微信");
  await sourceOption("").click();
  assert.deepEqual((await last("list")).filter.sourceIds, []);
  assert.equal((await last("list")).filter.includeUnknown, false);
  await sourceOption("com.example.long").click();
  assert.deepEqual(await filterLayout(), narrow);
  assert.ok((await source.getAttribute("title")).includes("Extended Edition"));
  await shot("source-long");
  await sourceOption("com.apple.finder").click();
  for (let i = 0; i < 10; i++) await sourceOption(`app.${i}`).click();
  assert.equal((await source.textContent()).trim(), "已选 12 项");
  assert.ok(await q("#source-control > span").evaluate((el) => el.scrollWidth <= el.clientWidth));
  assert.deepEqual(await filterLayout(), narrow);
  assert.ok(
    await q("#context").evaluate(
      (el) =>
        el.getBoundingClientRect().right <= innerWidth &&
        el.getBoundingClientRect().bottom <= innerHeight &&
        el.scrollWidth <= el.clientWidth
    )
  );
  await shot("source-narrow");
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 564, height: 660 });
  // Refresh after removing the preferred ID and all but one selected group.
  await page.evaluate(() => {
    window.fixtureSources = [
      ["访达", "访达"],
      ["com.example.Notes", "备忘录"],
    ];
    window.emit("history-changed");
  });
  await page.waitForFunction(
    () =>
      window.calls
        .filter(([cmd]) => cmd === "list")
        .at(-1)[1]
        .filter.sourceIds.join() === "访达"
  );
  await source.click();
  await sourceOption("访达").click();
  assert.equal(await sourceOption("").getAttribute("aria-pressed"), "true");
  await sourceOption("com.example.Notes").click();
  await q(".source-done").click();
  await page.evaluate(() => {
    window.fixtureSources = [["COM.EXAMPLE.NOTES", "备忘录"]];
    window.emit("history-changed");
  });
  await page.waitForFunction(
    () =>
      window.calls
        .filter(([cmd]) => cmd === "list")
        .at(-1)[1]
        .filter.sourceIds.join() === "COM.EXAMPLE.NOTES"
  );
  await q("#smart-search").click();
  await q('[data-ai="1"]').click();
  assert.equal((await last("list")).filter.aiCategory, "工作");
  await q("#history").evaluate((el) => (el.scrollTop = el.scrollHeight));
  await page.waitForFunction(() => window.calls.some(([cmd, args]) => cmd === "list" && args.filter.offset === 100));
  await q("#clip-100").waitFor();
  assert.equal(await q("#clip-1").count(), 0);
  await q("#clip-100").focus();
  await page.keyboard.press("Backspace");
  assert.equal((await last("clip_action")).action, "delete");
  // Desktop cards can be edited even if the history list has a different filter.
  await page.evaluate(() => window.emit("desktop-pin-editor", [2, "edit"]));
  await q("#edit-text").waitFor();
  assert.deepEqual(await last("detail"), { id: 2 });
  await q("#cancel").click();
  await page.evaluate(() => window.emit("desktop-pin-editor", [2, "rename"]));
  await q("#clip-title").fill("桌面片段");
  await q("#clip-title").press("Enter");
  assert.deepEqual(await last("clip_action"), { id: 2, action: "rename", value: "桌面片段" });
  await page.setViewportSize({ width: 570, height: 540 });
  await page.goto(base + "?pane=settings");
  await q("#record-shortcut").waitFor();
  await q("#pref-autostart:checked:enabled").waitFor({ state: "attached" });
  await shot("general");
  assert.equal(await q("#guide").count(), 0);
  await page.evaluate(() => (window.rejectAutostart = true));
  await q("#pref-autostart + span").click();
  await q("#autostart-status.error").waitFor();
  assert.equal(await q("#pref-autostart").isChecked(), true);
  await page.evaluate(() => (window.rejectAutostart = false));
  await q("#pref-autostart + span").click();
  await q("#autostart-status:not(.error)").waitFor();
  assert.deepEqual(await last("set_autostart"), { enabled: false });
  assert.equal(await q("#pref-autostart").isChecked(), false);
  await page.evaluate(() => {
    window.autostart = true;
    window.dispatchEvent(new Event("focus"));
  });
  await q("#pref-autostart:checked").waitFor({ state: "attached" });
  assert.equal(await q("#open-guide").isVisible(), false);
  await q("#settings-help").click();
  await q("#open-help").click();
  assert.deepEqual(await last("open_auxiliary"), { pane: "help" });
  await q("#settings-help").click();
  await q("#open-guide").click();
  await q("#guide-retention-trigger").click();
  await page.keyboard.press("Escape");
  assert.equal(await q("#guide-retention-trigger").getAttribute("aria-expanded"), "false");
  await q("#guide-next").click();
  await q("#guide #record-shortcut").waitFor();
  await page.keyboard.press("Escape");
  await q("#guide").waitFor({ state: "detached" });
  assert.equal(await q("#record-shortcut").isVisible(), true);
  assert.equal(await count("finish_guide"), 0);
  assert.equal(await count("save_settings"), 0);
  if (await page.evaluate(() => /Windows/.test(navigator.userAgent))) {
    const trigger = q("#ocr-preset-trigger");
    assert.equal(await trigger.locator("span").textContent(), "简体中文 + 英语");
    assert.equal(await q("#ocr-custom").isVisible(), false);
    await trigger.click();
    await shot("ocr-language");
    await page.getByRole("option", { name: "繁体中文 + 英语", exact: true }).click();
    await page.waitForFunction(() =>
      window.calls.some(([cmd, a]) => cmd === "save_settings" && a.settings.ocrLanguage)
    );
    assert.deepEqual((await last("save_settings")).settings, { ocrLanguage: "chi_tra+eng" });
    await trigger.click();
    await page.getByRole("option", { name: "自定义…", exact: true }).click();
    await q("#pref-ocr-language").fill("jpn+eng");
    await q("#pref-ocr-language").blur();
    assert.deepEqual((await last("save_settings")).settings, { ocrLanguage: "jpn+eng" });
  }
  for (const [label, placement] of [["固定位置", "top"], ["上次关闭位置", "last"], ["鼠标光标位置", "cursor"]]) {
    await q("#pref-placement-trigger").click();
    await q(".settings-scroll").dispatchEvent("scroll");
    await page.getByRole("option", { name: label, exact: true }).click();
    await page.waitForFunction(mode => window.calls.some(([name, args]) =>
      name === "save_settings" && args.settings.placement === mode), placement);
    assert.deepEqual((await last("save_settings")).settings, { placement });
    assert.equal(await q("#pref-placement-trigger span").innerText(), label);
  }
  const previousSaves = await count("save_settings");
  for (const ext of ["pastedepotbackup", "pastedepotwinbackup"]) {
    const path = `/fixture/历史备份.${ext}`;
    await page.evaluate((path) => (window.backupPath = path), path);
    await q("#settings-import").click();
    await q(".backup-status:not([aria-busy])").waitFor();
    const { filters } = (await last("plugin:dialog|open")).options;
    assert.deepEqual(filters[0].extensions, [
      "gggclipbackup",
      "gggclipboardbackup",
      "pastedepotbackup",
      "pastedepotwinbackup",
    ]);
    assert.deepEqual(await last("backup_import"), { path });
    assert.equal(await q(".backup-status").innerText(), "已导入 3 条片段、1 个分类");
    assert.equal(await q("#pref-retention-trigger span").innerText(), "45 天");
  }
  assert.equal(await count("save_settings"), previousSaves);
  await q("#record-mouse").evaluate((el) => el.scrollIntoView({ block: "center" }));
  await shot("shortcuts");
  await q("#record-shortcut").click();
  await page.keyboard.press("Control+Shift+Tab");
  await page.waitForFunction(() => window.calls.some(([cmd, a]) => cmd === "save_settings" && a.settings.shortcut));
  assert.equal((await last("save_settings")).settings.shortcut, "Control+Shift+Tab");
  await page.waitForFunction(() => window.calls.some(([cmd, a]) => cmd === "set_recording" && !a.active));
  assert.deepEqual(await last("set_recording"), { active: false, kind: "keyboard" });
  const beforeConflict = await count("save_settings");
  assert.equal(await q("#mouse-middle").isDisabled(), true);
  await q("#record-mouse").click();
  await page.mouse.click(120, 120, { button: "middle" });
  await q("#shortcut-note.shortcut-error").waitFor();
  assert.match(await q("#shortcut-note").innerText(), /中键已用于钉住和回收卡片/);
  assert.deepEqual(await last("check_shortcut"), { kind: "mouse", value: "Mouse2" });
  assert.deepEqual(await last("set_recording"), { active: false, kind: "mouse" });
  assert.equal(await count("save_settings"), beforeConflict);
  assert.equal(await q("#pref-mouse").inputValue(), "");
  await page.evaluate(() => window.emit("settings-changed", { capture: false, alwaysOnTop: true }));
  assert.equal(await q("#pref-capture").isChecked(), false);
  assert.equal(await q("#pref-top").isChecked(), true);
  await page.reload();
  for (const tab of ["cards", "sharing", "model"]) {
    await q("#tab-" + tab).click();
    await shot(tab);
    if (tab === "cards") {
      const restore = q("#pref-desktop-restore");
      assert.equal(await restore.isChecked(), true);
      for (const enabled of [false, true]) {
        await restore.locator("..").click();
        await page.waitForFunction(
          (value) =>
            window.calls.some(
              ([cmd, args]) => cmd === "save_settings" && args.settings.desktopRestoreClipboard === value
            ),
          enabled
        );
        assert.deepEqual((await last("save_settings")).settings, { desktopRestoreClipboard: enabled });
        assert.equal(await restore.isChecked(), enabled);
      }
      const gesture = q("#pref-desktop-click-trigger");
      assert.equal(await gesture.locator("span").textContent(), "单击粘贴");
      await gesture.click();
      await shot("desktop-click-options");
      await page.getByRole("option", { name: "双击粘贴" }).click();
      await page.waitForFunction(() =>
        window.calls.some(([name, args]) => name === "save_settings" && args.settings.desktopDoubleClick === true)
      );
      assert.deepEqual((await last("save_settings")).settings, { desktopDoubleClick: true });
      assert.equal(await gesture.locator("span").textContent(), "双击粘贴");
      await gesture.click();
      await page.getByRole("option", { name: "单击粘贴" }).click();
      await page.waitForFunction(() =>
        window.calls.some(([name, args]) => name === "save_settings" && args.settings.desktopDoubleClick === false)
      );
    }
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
  }
  assert.equal(await q("#pref-model-key").inputValue(), "");
  assert.equal(await q("#credential-state").textContent(), "已保存");
  assert.equal(await q("#credential-recover").isVisible(), false);
  assert.equal(await count("recover_credential"), 0);

  // Remote HTTP is an explicit endpoint choice, with separate credentials
  // and cloud consent. Changing the protocol must clear the draft key.
  const address = q("#pref-model-url");
  const warning = q("#model-http-warning");
  assert.equal(await warning.isVisible(), false);
  const remote = "http://model.invalid:8000/v1";
  await address.fill("https://model.invalid:8000/v1");
  assert.equal(await warning.isVisible(), false);
  await q("#pref-model-key").fill("https-fixture");
  await address.fill(remote);
  assert.equal(await warning.isVisible(), true);
  assert.equal(await q("#pref-model-key").inputValue(), "");
  await shot("model-http");
  await q("#model-test").click();
  const probe = await last("model_test");
  assert.equal(probe.model.url, remote);
  assert.ok(!probe.apiKey);
  assert.equal(probe.model.cloudConsent, false);
  await q("#model-save").click();
  await page.waitForFunction(() =>
    window.calls.some(([name, args]) => name === "save_settings" && args.settings.model)
  );
  const savedModel = (await last("save_settings")).settings.model;
  assert.equal(savedModel.url, remote);
  assert.equal(savedModel.cloudConsent, false);
  assert.equal(savedModel.enabled, false);
  assert.equal(savedModel.allowSearch, false);
  const dialogAction = async (selector, confirm) => {
    await page.evaluate((value) => (window.confirmDialog = value), confirm);
    const before = await count("plugin:dialog|message");
    await q(selector).click();
    await q("#pane-model:not([inert])").waitFor();
    assert.equal(await count("plugin:dialog|message"), before + 1);
  };
  const saves = await count("save_settings");
  await dialogAction("#pref-consent + .toggle-mark", false);
  assert.equal((await last("plugin:dialog|message")).title, "允许云端分析？");
  assert.equal(await count("save_settings"), saves);
  assert.equal(await q("#pref-consent").isChecked(), false);
  await dialogAction("#pref-consent + .toggle-mark", true);
  assert.equal((await last("save_settings")).settings.model.cloudConsent, true);
  assert.equal(await q("#pref-model").isChecked(), false);
  await q("#pref-model + .toggle-mark").click();
  await dialogAction("#model-rebuild", false);
  assert.equal(await count("model_retry"), 0);
  await dialogAction("#model-rebuild", true);
  assert.equal(await count("model_retry"), 1);
  assert.deepEqual(await last("model_retry"), { rebuild: true });

  // A locked store after an upgrade can be read without enabling indexing or
  // consenting to cloud requests. Never submit a draft address or retype a key.
  await page.goto(base + "?pane=settings&locked");
  await q("#tab-model").click();
  const keyState = (state) =>
    page.waitForFunction((s) => document.querySelector("#credential-state")?.textContent === s, state);
  const noModelRequests = async () => {
    for (const cmd of ["model_test", "model_retry", "save_settings", "plugin:dialog|message"])
      assert.equal(await count(cmd), 0, cmd);
  };
  await keyState("未读取到");
  assert.deepEqual(await last("recover_credential"), { interactive: false });
  assert.equal(await q("#pref-model").isChecked(), false);
  assert.equal(await q("#pref-consent").isChecked(), false);
  assert.equal(await q("#pref-model-key").getAttribute("placeholder"), "留空保留已存密钥");
  assert.equal(await q("#credential-recover").isEnabled(), true);
  await shot("model-locked");
  await q("#pref-model-url").fill("https://draft.invalid/v1");
  assert.equal(await q("#credential-recover").isVisible(), false);
  await q("#pref-model-url").fill("https://model.invalid/v1");
  await q("#pref-model-name").fill("unsaved-model");
  await page.evaluate(() => (window.denyRecovery = true));
  await q("#credential-recover").click();
  await keyState("未读取到");
  assert.deepEqual(await last("recover_credential"), { interactive: true });
  assert.equal((await q("body").textContent()).includes("PRIVATE_VAULT_ERROR"), false);
  await page.evaluate(() => (window.denyRecovery = false));
  await q("#credential-recover").click();
  await keyState("已保存");
  assert.deepEqual(await last("recover_credential"), { interactive: true });
  assert.equal(await q("#pref-model-key").inputValue(), "");
  assert.equal(await q("#pref-model-name").inputValue(), "unsaved-model");
  assert.equal(await q("#clear-key-row").isVisible(), true);
  assert.equal(await q("#credential-recover").isVisible(), false);
  await noModelRequests();

  await page.reload();
  await keyState("未读取到");
  await page.evaluate(() => {
    window.unlocked = true;
    window.dispatchEvent(new Event("focus"));
    window.dispatchEvent(new Event("focus"));
  });
  await keyState("已保存");
  assert.deepEqual(await last("recover_credential"), { interactive: false });
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  assert.equal(await count("recover_credential"), 2);
  assert.equal(await q("#pref-model-key").inputValue(), "");
  await q("#clear-key-row label").click();
  await keyState("保存后清除");
  assert.equal(await q("#pref-model-key").isDisabled(), true);
  await noModelRequests();

  await page.goto(base + "?pane=settings&no-key");
  await keyState("未设置");
  assert.equal(await count("recover_credential"), 0);
  assert.equal(await q("#credential-recover").isVisible(), false);
  assert.equal(await q("#clear-key-row").isVisible(), false);
  await q("#pref-model-key").fill("fixture-draft");
  await keyState("未保存");
  await noModelRequests();
  await q("#pref-model-name").fill("");
  await q("#model-save").click();
  await page.waitForFunction(() => window.calls.some(([cmd]) => cmd === "save_settings"));
  assert.equal((await last("save_settings")).apiKey, "fixture-draft");
  assert.equal((await last("save_settings")).settings.model.model, "");
  await page.setViewportSize({ width: cardWidth, height: 124 });
  await page.goto(base + "?pane=desktop-pin");
  await q('#pin-paste[aria-disabled="false"]').waitFor();
  assert.equal(await count("snapshot"), 0);
  assert.equal(await count("list"), 0);
  assert.deepEqual(await last("desktop_pin_view"), {});
  assert.equal(await q("#history,button,header").count(), 0);
  assert.deepEqual(await q("#pin-paste").evaluate(cardLayout), historyLayout);
  await shot("desktop-pin");
  // An opaque document canvas hides the actual desktop even when both the
  // body and the native WebView are configured to allow transparency.
  const pinPng = await page.screenshot({ omitBackground: true });
  const alpha = await page.evaluate(async (png) => {
    const img = new Image();
    img.src = "data:image/png;base64," + png;
    await img.decode();
    const { width: w, height: h } = img;
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(img, 0, 0);
    const at = (x, y) => ctx.getImageData(x, y, 1, 1).data[3];
    return [at(0, 0), at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1), at(w / 2, h / 2)];
  }, pinPng.toString("base64"));
  assert.deepEqual(alpha, [0, 0, 0, 0, 255], "transparent pin corners and opaque card body");
  await page.mouse.move(25, 58);
  await page.mouse.down();
  await page.mouse.move(110, 65);
  await page.mouse.move(25, 58);
  await page.mouse.up();
  if (!(await page.evaluate(() => /Mac/.test(navigator.userAgent))))
    assert.equal(await count("plugin:window|start_dragging"), 1);
  assert.equal(await count("paste_desktop_pin"), 0);
  await q("#pin-paste .card-text").click();
  assert.equal(await q("#pin-status").textContent(), "已回贴");
  assert.deepEqual(await last("paste_desktop_pin"), {});
  await q("#pin-paste .card-foot").click();
  assert.equal(await count("paste_desktop_pin"), 2);
  // Existing pins react immediately to a settings change. In double-click
  // mode the first click, a drag and a middle click must never paste.
  const setGesture = async (desktopDoubleClick) => {
    await page.evaluate(
      (desktopDoubleClick) => window.__TAURI_INTERNALS__.invoke("save_settings", { settings: { desktopDoubleClick } }),
      desktopDoubleClick
    );
    await page.waitForFunction(
      (text) => document.querySelector("#pin-paste[aria-disabled=false]")?.title.startsWith(text),
      desktopDoubleClick ? "双击粘贴" : "单击粘贴"
    );
  };
  await setGesture(true);
  await q("#pin-paste .card-text").click();
  assert.equal(await count("paste_desktop_pin"), 2);
  await page.mouse.move(25, 58);
  await page.mouse.down();
  await page.mouse.move(85, 62, { steps: 4 });
  await page.mouse.up();
  assert.equal(await count("paste_desktop_pin"), 2);
  await q("#pin-paste .card-foot").dblclick();
  assert.equal(await count("paste_desktop_pin"), 3);
  await setGesture(false);
  await q("#pin-paste .card-head").click();
  assert.equal(await count("paste_desktop_pin"), 4);
  await setGesture(true);
  const refreshPin = async (clip) =>
    page.evaluate((clip) => {
      window.pinContent = clip;
      window.emit("desktop-pin-refresh");
    }, clip);
  await refreshPin({ preview: "<b>不渲染标签</b> " + "更新后的内容。".repeat(100) });
  await page.waitForFunction(() => document.querySelector("#pin-paste .card-text")?.textContent.startsWith("<b>"));
  assert.equal(await q("#pin-paste b").count(), 0);
  await refreshPin({ kind: "image" });
  await q(".card-image.loaded").waitFor();
  assert.deepEqual(await last("clip_image"), { id: 2, thumbnail: true });
  await refreshPin({ kind: "file", preview: "样本.txt", filePath: "/test/样本.txt" });
  await page.getByText("测试文件正文").waitFor();
  assert.deepEqual(await last("file_preview"), { id: 2, card: true });
  await modifiedMiddleClick(q("#pin-paste"));
  assert.equal(await count("close_desktop_pin"), 0);
  await q("#pin-paste .card-text").click({ button: "middle" });
  assert.deepEqual(await last("close_desktop_pin"), {});
  assert.equal(await count("recall_desktop_pins"), 0);
  assert.equal(await count("close_desktop_pin"), 1);
  assert.equal(await count("paste_desktop_pin"), 4);
  assert.equal(await count("clip_action"), 0);
  assert.deepEqual(errors, []);
  // Exercise the real Tauri JS menu adapter, including the nested IPC channels.
  const openPinMenu = async () => {
    const before = await count("plugin:menu|popup");
    await q("#pin-paste").click({ button: "right" });
    await page.waitForFunction((n) => window.calls.filter(([cmd]) => cmd === "plugin:menu|popup").length > n, before);
    return page.evaluate(() => window.pinMenu.map(({ text }) => text));
  };
  const invokeMenu = (name, child) =>
    page.evaluate(
      ([name, child]) => {
        const entry = window.pinMenu.find((item) => item.text === name);
        const item = child ? entry.items.find((item) => item.text === child) : entry;
        item.handler.onmessage("test-menu-item");
      },
      [name, child]
    );
  const fileItems = await openPinMenu();
  assert.ok(fileItems.includes("定位原文件") && fileItems.includes("生成局域网分享链接"));
  assert.ok(!fileItems.includes("编辑纯文本…"));
  assert.equal(await count("paste_desktop_pin"), 4);
  await invokeMenu("定位原文件");
  assert.deepEqual(await last("open_clip"), { id: 2, reveal: true });
  await refreshPin({ kind: "text", pinned: true });
  await q("#pin-paste.text").waitFor();
  const items = await openPinMenu();
  assert.ok(items.includes("取消置顶") && items.includes("编辑纯文本…"));
  assert.equal(await count("plugin:resources|close"), 1);
  await invokeMenu("预览");
  assert.deepEqual(await last("open_auxiliary"), { pane: "preview", item: 2 });
  await invokeMenu("复制");
  assert.deepEqual(await last("clip_copy"), { id: 2, paste: false });
  await invokeMenu("保存到分类", "收藏");
  assert.deepEqual(await last("clip_action"), { id: 2, action: "category", category: 2 });
  assert.equal(await q("#pin-status").textContent(), "已保存到「收藏」");
  await invokeMenu("编辑纯文本…");
  assert.deepEqual(await last("desktop_pin_editor"), { action: "edit" });
  await invokeMenu("重命名…");
  assert.deepEqual(await last("desktop_pin_editor"), { action: "rename" });
  await invokeMenu("取消置顶");
  assert.deepEqual(await last("clip_action"), { id: 2, action: "pin" });
  assert.equal(await count("paste_desktop_pin"), 4);
  await invokeMenu("粘贴");
  assert.equal(await count("paste_desktop_pin"), 5);
  await page.evaluate(() => (window.appendId = 2));
  await openPinMenu();
  assert.equal(await page.evaluate(() => window.pinMenu.find((item) => item.text === "编辑纯文本…").enabled), false);
  await invokeMenu("回收这张卡片");
  assert.equal(await count("close_desktop_pin"), 2);
  await invokeMenu("全部回收");
  assert.equal(await count("recall_desktop_pins"), 1);
  assert.equal(await count("clip_action"), 2);
  await invokeMenu("删除");
  assert.deepEqual(await last("clip_action"), { id: 2, action: "delete" });
  assert.equal(await count("snapshot"), 0);
  assert.equal(await count("list"), 0);
  assert.deepEqual(errors, []);
  // A native pin can start a group without also pasting the clicked card.
  await setGesture(false);
  const selectPin = async () => {
    if (process.platform === "darwin" && multiModifier === "Control") {
      await q("#pin-paste").dispatchEvent("click", { ctrlKey: true, button: 0 });
    } else await q("#pin-paste").click({ modifiers: [multiModifier] });
  };
  await selectPin();
  await q("#pin-paste.selected .selection-order").waitFor();
  assert.equal(await q("#pin-paste .selection-order").textContent(), "1");
  assert.equal(await count("paste_desktop_pin"), 5);
  const group = [3, 2, 1];
  const setPinSelection = (ids) =>
    page.evaluate((ids) => {
      window.pinSelection = ids;
      window.emit("desktop-pin-selection", ids);
    }, ids);
  await setPinSelection(group);
  assert.equal(await q("#pin-paste .selection-order").textContent(), "2");
  await shot("desktop-selection");
  const groupItems = await openPinMenu();
  for (const title of ["已选 3 条", "粘贴", "合并复制", "保存到分类", "回收所选卡片", "取消多选"])
    assert.ok(groupItems.includes(title), title);
  assert.ok(!groupItems.includes("重命名…"));
  await invokeMenu("合并复制");
  assert.deepEqual(await last("copy_selection"), { ids: group });
  await invokeMenu("保存到分类", "收藏");
  assert.deepEqual(await last("selection_action"), { ids: group, action:"category", category:2 });
  await invokeMenu("回收所选卡片");
  assert.deepEqual(await last("recall_selected_pins"), { ids: group });
  await page.evaluate(() => (window.confirmDialog = false));
  await invokeMenu("删除所选片段…");
  assert.match((await last("plugin:dialog|message")).message, /3 条/);
  assert.equal(await count("selection_action"), 1);
  await invokeMenu("粘贴");
  assert.deepEqual(await last("paste_selection"), { ids: group });
  await page.evaluate(() => window.finishPaste());
  const moves = await count("plugin:window|start_dragging");
  await page.mouse.move(38, 60);
  await page.mouse.down();
  await page.mouse.move(88, 63, {steps: 4});
  await page.waitForFunction(() => window.calls.some(([name]) => name === "start_drag"));
  const exportPin = await last("start_drag");
  assert.deepEqual(exportPin.ids, group);
  assert.equal(exportPin.id, 2);
  assert.ok(exportPin.preview.width > cardWidth);
  await page.mouse.up();
  await page.evaluate(() => window.endNativeDrag(false));
  assert.doesNotMatch(await q("#pin-status").textContent(), /未完成拖放|合并粘贴/);
  assert.equal(await count("plugin:window|start_dragging"), moves);
  assert.equal(await count("paste_selection"), 1);
  assert.equal(await count("paste_desktop_pin"), 5);
  await openPinMenu();
  await invokeMenu("取消多选");
  await q("#pin-paste .selection-order").waitFor({state: "detached"});
  assert.deepEqual(await last("desktop_pin_selection"), { action: "clear" });

  // Plain clicks exit the shared selection, even on a different pin or
  // when only one numbered pin is left. No click may also trigger paste.
  const pin = q("#pin-paste");
  const clearByClick = async (ids) => {
    await setPinSelection(ids);
    const before = await count("desktop_pin_selection");
    assert.match(await pin.getAttribute("title"), /^单击取消多选/);
    await pin.click();
    assert.equal(await count("paste_selection"), 1);
    assert.equal(await count("paste_desktop_pin"), 5);
    assert.equal(await count("desktop_pin_selection"), before + 1);
    assert.deepEqual(await last("desktop_pin_selection"), { action: "clear" });
    assert.deepEqual(await page.evaluate(() => window.pinSelection), []);
    assert.match(await pin.getAttribute("title"), /^(单击|双击)粘贴/);
    assert.equal(await pin.getAttribute("aria-pressed"), "false");
    assert.equal(await pin.locator(".selection-order").count(), 0);
  };
  await clearByClick(group);
  await clearByClick([3, 1]);
  await clearByClick([2]);
  await setPinSelection(group);
  await pin.dblclick();
  assert.deepEqual(await page.evaluate(() => window.pinSelection), []);
  assert.equal(await count("paste_desktop_pin"), 5, "the second click of a clear gesture should not paste");
  await setGesture(true);
  await clearByClick(group);
  await setPinSelection(group);
  await selectPin();
  assert.deepEqual(await page.evaluate(() => window.pinSelection), [3, 1]);
  await selectPin();
  assert.deepEqual(await page.evaluate(() => window.pinSelection), [3, 1, 2]);
  assert.equal(await pin.locator(".selection-order").textContent(), "3");
  await clearByClick([3, 1, 2]);
  await pin.click();
  assert.equal(await count("paste_desktop_pin"), 5);
  await pin.dblclick();
  assert.equal(await count("paste_desktop_pin"), 6);
  await setGesture(false);
  await pin.click();
  assert.equal(await count("paste_desktop_pin"), 7);
  assert.equal(await count("paste_selection"), 1);
  await guideChecks(page, q, count, last, shot);
  assert.deepEqual(errors, []);
  console.log("History, desktop pins, settings, first-run and help checks passed.");
}

async function guideChecks(page, q, count, last, shot) {
  const topics = [
    ["history", "search", "categories", "capture"],
    ["paste", "startup", "preview", "translation"],
    ["desktop", "selection", "edit", "cards"],
    ["smart", "sharing", "backup", "model"],
  ];
  const illustrated = ["history", "search", "paste", "categories", "selection", "desktop", "sharing", "backup", "smart", "startup"];
  const manual = q("#feature-manual");
  const closeManual = async () => {
    await q("#manual-close").click();
    await manual.waitFor({ state: "detached" });
  };
  const player = q("#guide .demo-player");
  const verifyScene = async (root, topic) => {
    assert.equal(await root.count(), 1);
    assert.equal(await root.getAttribute("data-topic-id"), topic);
    assert.ok(await root.locator(".demo-stage svg").first().isVisible(), topic);
    assert.ok((await root.locator(".demo-caption").innerText()).trim(), topic);
    assert.ok((await root.locator(".demo-beat").count()) >= 2, topic);
  };
  // Report accidental web clipboard use alongside the Tauri calls, without
  // letting either route reach the system clipboard.
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: Object.fromEntries(["read", "write", "readText", "writeText"].map(
        method => [method, async () => { window.calls.push(["clipboard." + method]); }]
      )),
    });
  });
  const verifyPassive = async () => {
    const actions = await page.evaluate(() => window.calls.map(([name]) => name).filter(name =>
      /^(clipboard\.|clip_|copy_|paste_|list$|detail$|selection_action|pin_to_desktop|start_drag)/.test(name) ||
      /^(save_settings|set_autostart|set_recording|share_create|share_action|backup_|model_test|finish_guide)/.test(name)
    ));
    assert.deepEqual(actions, []);
  };
  await page.setViewportSize({ width: 570, height: 540 });
  const firstRun = base + "?pane=settings&first-run";
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto(firstRun);
  await player.waitFor();
  await verifyScene(player, "history");
  assert.equal(await player.getAttribute("data-playing"), "true");
  // Verify visible motion rather than trusting a play icon alone.
  const cursor = player.locator(".demo-cursor");
  const startX = await cursor.evaluate(el => el.getBoundingClientRect().x);
  await page.waitForFunction(x => document.querySelector("#guide .demo-cursor").getBoundingClientRect().x !== x, startX);
  await player.locator(".demo-toggle").click();
  assert.equal(await player.getAttribute("data-playing"), "false");
  assert.ok(await cursor.evaluate(async el => {
    const before = el.getBoundingClientRect().x;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    return el.getBoundingClientRect().x === before;
  }));
  await player.locator(".demo-beat").first().click();
  const caption = player.locator(".demo-caption");
  const first = await caption.innerText();
  await player.locator(".demo-beat").nth(1).click();
  assert.equal(await player.getAttribute("data-beat"), "2");
  assert.notEqual(await caption.innerText(), first);
  await player.locator(".demo-replay").click();
  assert.equal(await player.getAttribute("data-beat"), "1");
  assert.equal(await caption.innerText(), first);
  assert.equal(await player.getAttribute("data-playing"), "true");
  await q("#guide-capture + span").click();
  await player.locator('[data-demo-topic="search"]').click();
  await verifyScene(player, "search");
  await q("#guide-manual").click();
  await manual.waitFor();
  const watch = manual.locator("details[open] .manual-watch").first();
  await watch.click();
  await verifyScene(manual.locator(".demo-player"), "search");
  await watch.click();
  await manual.locator(".demo-player").waitFor({ state: "detached" });
  const areas = manual.locator("nav button");
  assert.equal(await areas.count(), 4);
  for (const area of await areas.all()) {
    await area.click();
    assert.equal(await area.getAttribute("aria-pressed"), "true");
    assert.ok(await manual.locator("details > summary").count());
    assert.ok(await manual.locator("details").evaluateAll(groups => groups.every(group => {
      const terms = [...group.querySelectorAll("dl > dt")];
      return terms.length && terms.every(term => term.textContent.trim() &&
        term.nextElementSibling?.matches("dd") && term.nextElementSibling.textContent.trim());
    })));
  }
  // Search across areas, then dismiss the query and manual independently.
  await areas.first().click();
  const query = q("#manual-query");
  await query.fill("保留");
  assert.equal(await manual.locator("details[open] dt").first().innerText(), "历史保留天数");
  await query.fill("api  密钥");
  await manual.locator("details[open] dt").filter({ hasText: /api\s*密钥/i }).first().waitFor();
  await query.press("Escape");
  assert.equal(await query.inputValue(), "");
  assert.ok(await manual.isVisible());
  await query.press("Escape");
  await manual.waitFor({ state: "detached" });
  await verifyScene(player, "search");
  assert.equal(await q("#guide-capture").isChecked(), false);
  await verifyPassive();
  await q("#guide-skip").click();
  await q("#guide").waitFor({ state: "detached" });
  assert.equal(await q(".demo-player").count(), 0);
  // Check after the guide puts the live recorder back. Include hidden panes,
  // disabled inputs and the original selects behind custom dropdowns.
  const form = q("#settings-form");
  const fields = form.locator(":is(input, select, button, textarea)[id]");
  const missing = await fields.evaluateAll(nodes => nodes.filter(
    node => !node.getAttribute("aria-description")?.trim()).map(node => node.id));
  assert.deepEqual(missing, [], "Settings controls without an explanation: " + missing.join(", "));
  const help = q("#settings-help");
  const repository = q("#open-github");
  const checkRepository = async () => {
    assert.equal(await count("open_link"), 1);
    assert.deepEqual(await last("open_link"), { url: "https://github.com/gzrcooling/gggclip" });
    assert.equal(await q("#help-actions").isVisible(), false);
    assert.equal(await help.getAttribute("aria-expanded"), "false");
    assert.equal(await count("save_settings"), 0);
  };
  assert.equal(await form.locator(".settings-section .option-help, .settings-intro").count(), 0);
  assert.equal(await q("#help-actions").isVisible(), false);
  await help.click();
  assert.equal(await repository.innerText(), "GitHub 仓库");
  assert.equal(await count("open_link"), 0);
  await shot("settings-help");
  await repository.click();
  await checkRepository();
  await help.click();
  await page.keyboard.press("ArrowDown");
  assert.equal(await q("#open-guide").evaluate(el => el === document.activeElement), true);
  await page.keyboard.press("Escape");
  assert.equal(await q("#help-actions").isVisible(), false);
  await help.click();
  await q("#tab-model").click();
  assert.equal(await q("#help-actions").isVisible(), false);
  await help.click();
  await q("#open-manual").click();
  await manual.locator("details[open] dl > dt").first().waitFor();
  assert.equal(await manual.locator("nav button[aria-pressed=true]").innerText(), "共享与模型");
  await closeManual();
  await q("#tab-general").click();
  assert.equal(await count("finish_guide"), 1);
  assert.equal(await count("save_settings"), 0);
  assert.equal(await count("set_autostart"), 0);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(firstRun);
  const guideStep = async (index) => {
    await q(`#guide-step[data-step="${index}"]`).waitFor();
    assert.ok(await q("#guide-next").isVisible());
    assert.ok(await q("#guide-skip").isVisible());
    await shot("guide-" + index);
    assert.equal(await player.locator("[data-demo-topic]").count(), topics[index - 1].length);
    for (const topic of topics[index - 1]) {
      await player.locator(`[data-demo-topic="${topic}"]`).click();
      await verifyScene(player, topic);
      assert.equal(await player.getAttribute("data-playing"), "false");
    }
  };
  await guideStep(1);
  await q("#guide-retention-trigger").click();
  await page.getByRole("option", { name: "14 天", exact: true }).click();
  await q("#guide-capture + span").click();
  await q("#guide-next").click();
  await guideStep(2);
  assert.equal(await q("#guide #mouse-middle").isDisabled(), true);
  await q("#guide-back").click();
  assert.equal(await q("#guide-capture").isChecked(), false);
  await q("#guide-next").click();
  await q("#guide-next").click();
  await guideStep(3);
  assert.equal(await q("#guide-autostart").isChecked(), true);
  await q("#guide-autostart + span").click();
  await q("#guide-desktop-restore + span").click();
  await q("#guide-next").click();
  await guideStep(4);
  await q("#guide-ocr + span").click();
  await verifyPassive();
  await page.evaluate(() => (window.rejectAutostart = true));
  await q("#guide-next").click();
  await q("#guide-error:not(:empty)").waitFor();
  assert.equal(await count("finish_guide"), 0);
  assert.equal(await count("save_settings"), 0);
  await page.evaluate(() => (window.rejectAutostart = false));
  await q("#guide-next").click();
  await q("#guide").waitFor({ state: "detached" });
  assert.equal(await count("finish_guide"), 1);
  assert.deepEqual(await last("set_autostart"), { enabled: false });
  assert.equal(await count("save_settings"), 1);
  assert.deepEqual((await last("save_settings")).settings, {
    capture: false, retentionDays: 14, desktopRestoreClipboard: false, ocr: false,
  });
  assert.equal(await q(".demo-player").count(), 0);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setViewportSize({ width: 860, height: 670 });
  await page.goto(base + "?pane=help");
  await q("#help-history .help-figure").waitFor();
  assert.equal(await q("#help-nav [data-topic]").count(), illustrated.length);
  await shot("help");
  await q("#help-manual").click();
  await manual.locator("details[open] .manual-watch").first().waitFor();
  await closeManual();
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 500, height: 420 });
  const enlarged = q("#help-zoom .demo-player");
  for (const topic of illustrated) {
    await q(`#help-nav [data-topic="${topic}"]`).click();
    await q(`#help-${topic} .help-figure`).click();
    await q("#help-zoom[open]").waitFor();
    await verifyScene(enlarged, topic);
    if (topic === "desktop") await shot("help-zoom");
    await q("#help-zoom-close").click();
    await enlarged.waitFor({ state: "detached" });
    assert.equal(await q("#help-zoom").isVisible(), false);
  }
  await verifyPassive();
  assert.equal(await count("snapshot"), 0);

  // Check the wider English menu and keyboard activation in a narrow dark window.
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "language", { value: "en-US" });
    Object.defineProperty(navigator, "languages", { value: ["en-US"] });
  });
  await page.setViewportSize({ width: 360, height: 420 });
  await page.goto(base + "?pane=settings");
  await help.click();
  await page.keyboard.press("ArrowUp");
  assert.equal(await repository.innerText(), "GitHub repository");
  assert.ok(await repository.evaluate(el => {
    const rect = el.getBoundingClientRect();
    return document.activeElement === el && rect.left >= 0 && rect.right <= innerWidth &&
      rect.bottom <= innerHeight && el.scrollWidth <= el.clientWidth;
  }));
  await shot("settings-help-en");
  await page.keyboard.press("Enter");
  await checkRepository();
}

async function diagnose(page, q, pick, last, errors) {
  // Keep checking independent scenarios even when an earlier assertion fails.
  async function check(name, expected, run) {
    let actual;
    try {
      actual = await run();
      assert.deepEqual(actual, expected);
      console.log(JSON.stringify({ name, passed: true, expected, actual }));
    } catch (error) {
      process.exitCode = 1;
      console.error(JSON.stringify({ name, passed: false, expected, actual: actual ?? { error: error.message } }));
    }
  }
  const capture = () => page.evaluate(async () => (await window.__TAURI_INTERNALS__.invoke("snapshot")).settings.capture);
  await check("Enter with automatic paste off", [["copy_selection", { ids: [3, 1] }]], async () => {
    await page.goto(base + "?drop&copy-only");
    await q("#clip-3").click();
    await pick(1);
    assert.equal(await q(".cards .selected").count(), 2);
    await page.keyboard.press("Enter");
    return page.evaluate(() => window.calls.filter(([cmd]) => cmd === "copy_selection" || cmd === "paste_selection"));
  });
  await check("Explicit menu paste with automatic paste off", { ids: [3, 1] }, async () => {
    await q("#clip-3").click({ button: "right" });
    await page.getByRole("menuitem", { name: "粘贴" }).focus();
    await page.keyboard.press("Enter");
    const result = await last("paste_selection");
    await page.evaluate(() => window.finishPaste());
    return result;
  });
  await check("Newest capture change survives an earlier rejection", { checked: false, stored: false }, async () => {
    await page.goto(base + "?pane=settings&fail-first");
    await q("#pref-capture + span").click();
    await page.waitForFunction(() => typeof window.failFirst === "function");
    await q("#pref-capture + span").click();
    await q("#pref-capture + span").click();
    await page.evaluate(() => window.failFirst());
    await page.waitForFunction(() => window.calls.filter(([name]) => name === "save_settings").length === 3);
    return { checked: await q("#pref-capture").isChecked(), stored: await capture() };
  });
  await check("Capture after rejected save", { checked: true, stored: true }, async () => {
    await page.goto(base + "?pane=settings&fail-save");
    await q("#pref-capture + span").click();
    await q("#dialog-toast:not(:empty)").waitFor();
    assert.equal((await last("save_settings")).settings.capture, false);
    await q("#tab-cards").click();
    await q("#tab-general").click();
    return { checked: await q("#pref-capture").isChecked(), stored: await capture() };
  });
  await check("Skip first run after rejected save", { autostart: true, capture: true }, async () => {
    await page.goto(base + "?pane=settings&first-run&fail-save");
    await q("#guide-capture + span").click();
    await q("#guide-next").click();
    await q("#guide-next").click();
    await q("#guide-autostart + span").click();
    await q("#guide-next").click();
    await q("#guide-next").click();
    await q("#guide-error:not(:empty)").waitFor();
    assert.equal((await last("save_settings")).settings.capture, false);
    await q("#guide-skip").click();
    await q("#guide").waitFor({ state: "detached" });
    const autostart = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("autostart_enabled"));
    return { autostart, capture: await capture() };
  });
  await check("Explain a failed login rollback", { enabled: false, warned: true }, async () => {
    await page.goto(base + "?pane=settings&first-run&fail-save&fail-rollback");
    await q("#guide-capture + span").click();
    await q("#guide-next").click();
    await q("#guide-next").click();
    await q("#guide-autostart + span").click();
    await q("#guide-next").click();
    await q("#guide-next").click();
    await q("#guide-error:not(:empty)").waitFor();
    const enabled = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("autostart_enabled"));
    return { enabled, warned: (await q("#guide-error").textContent()).includes("开机启动仍然关闭") };
  });
  // WebKitGTK 2.50.6 can expose "C" for both navigator fields under C.UTF-8.
  assert.deepEqual(errors, []);
  await check("First run with WebKitGTK C language", { visible: true, errors: [] }, async () => {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "language", { value: "C" });
      Object.defineProperty(navigator, "languages", { value: ["C"] });
    });
    await page.goto(base + "?pane=settings&first-run");
    const visible = await q("#guide").waitFor().then(() => true, () => false);
    return { visible, errors: errors.splice(0) };
  });
}
