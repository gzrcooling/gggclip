// npm run build && node scripts/performance-check.mjs [--quick]
// Use GGGCLIP_UI_ROWS=10001 with --quick --strict to check the database page limit.
// Measure the built WebView UI in isolated Chromium. Synthetic command responses
// exclude native startup, IPC, SQLite, real clipboard access and media decoding.
// Missing app icons exercise fallback rendering and the ten-second retry cache.
// No trace, profile or user data is persisted. A JSON report goes to stdout.
// --strict exits nonzero on a detected interaction regression, after reporting.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { preview } from "vite";

const quick = process.argv.includes("--quick");
const sizes = quick ? [50, 500] : [100, 1000, 5000];
const total = Number(process.env.GGGCLIP_UI_ROWS ?? (quick ? 1000 : 12000));
assert.ok(Number.isInteger(total) && total >= 1000 && total <= 100000, "GGGCLIP_UI_ROWS must be 1000–100000");
const repetitions = quick ? 2 : 10;
const round = (n) => Math.round(n * 100) / 100;
function stats(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const quantile = (fraction) => round(sorted[Math.ceil(fraction * samples.length) - 1]);
  return { n: samples.length, p50: quantile(0.5), p95: quantile(0.95), max: quantile(1) };
}

function fixture(total) {
  const label = new URLSearchParams(location.search).get("pane") || "main";
  const callbacks = [], events = {};
  const settings = {
    capture: true, retentionDays: 0, autoPaste: true, desktopDoubleClick: false, desktopRestoreClipboard: true,
    alwaysOnTop: false, recentUse: false, shortcut: "Control+Shift+KeyV", mouseShortcut: "", placement: "cursor",
    cardSource: true, cardTime: true, cardKind: true, cardPin: true, cardCurrent: true, cardAi: true, cardDetails: true,
    ocr: false, ocrLanguage: "eng", sharing: false, shareMinutes: 15, sharePort: 0, shareQr: true, shareCopy: true,
    shareExternal: false, model: { enabled: false, url: "", model: "", cloudConsent: false, allowSearch: false, sendImages: false },
  };
  const start = Date.now();
  const source = (i) => ["com.example.app" + i, "示例应用 " + String(i).padStart(5, "0")];
  const p = window.perfFixture = {
    sources: 100, inserted: 0, lists: [], tasks: [], errors: [], iconCalls: 0,
    emit(name) {
      for (const fn of events[name] || []) fn({ event: name, payload: null });
    },
    frame: () => new Promise((resolve) => requestAnimationFrame(resolve)),
    async awaitFrame(test) {
      const begin = performance.now();
      while (!test()) {
        if (performance.now() - begin > 5000) throw Error("Timeout waiting for " + test);
        await p.frame();
      }
    },
    input(id, text) {
      const field = document.getElementById(id);
      field.value = text;
      field.dispatchEvent(new InputEvent("input", { bubbles: true }));
    },
  };
  new PerformanceObserver((entries) => {
    for (const { startTime, duration } of entries.getEntries()) p.tasks.push({ startTime, duration });
  }).observe({ type: "longtask" });
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { label } },
    transformCallback(fn) { return callbacks.push(fn) - 1; },
    async invoke(cmd, a = {}) {
      switch (cmd) {
        case "plugin:event|listen": return (events[a.event] ??= []).push(callbacks[a.handler]);
        case "plugin:app|version": return "1.0.3";
        case "snapshot": return {
          settings, categories: [{ id: 0, name: "历史", icon: "history" }], desktopPins: [], accessibility: true,
          smart: { ocr: "", model: "", ocrDone: 0, ocrTotal: 0, modelDone: 0, modelTotal: 0 },
        };
        case "sources": return Array.from({ length: p.sources }, (_, i) => source(i));
        case "app_icon": p.iconCalls++; return new ArrayBuffer(0);
        case "autostart_enabled": return true;
        case "share_network": return "127.0.0.1";
        case "share_list": return [];
        case "model_related": return [];
        case "list": {
          const { query, offset, limit } = a.filter;
          // Match PAGE_SIZE in model.rs and the per-request clamp in store/search.rs.
          const end = Math.min(total + p.inserted, offset + Math.min(10000, limit ?? 50));
          p.lists.push({ query, offset, limit, end });
          const clips = Array.from({ length: end - offset }, (_, index) => {
            const position = index + offset + 1;
            const id = position <= p.inserted ? total + position : position - p.inserted;
            const [sourceId, name] = source(id % 100);
            return {
              id, category: 0, kind: id % 7 === 0 ? "html" : "text", title: null,
              preview: query + " 项目汇总记录 " + id + " · 请检查会议时间和文档。".repeat(4),
              capturedAt: start - id * 60000, pinned: false, source: name, sourceId,
              current: id === 1, aiCategory: null, caption: "60 字符",
            };
          });
          return { clips, more: end < total + p.inserted };
        }
        default: p.errors.push(cmd); throw Error("Missing fixture for " + cmd);
      }
    },
  };
}

const server = await preview({ preview: { host: "127.0.0.1", port: 0, open: false } });
const base = server.resolvedUrls.local[0];
const errors = [];
const report = { quick, total, issues: [] };
let browser;
try {
  browser = await chromium.launch({ channel: process.env.GGGCLIP_BROWSER || "chrome" });
  report.chromium = browser.version();
  const page = await browser.newPage({ locale: "zh-CN", viewport: { width: 564, height: 660 } });
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.addInitScript(fixture, total);
  const cdp = await page.context().newCDPSession(page);
  async function memory() {
    await cdp.send("HeapProfiler.collectGarbage");
    const { usedSize } = await cdp.send("Runtime.getHeapUsage");
    const { nodes, jsEventListeners } = await cdp.send("Memory.getDOMCounters");
    const { elements, icons } = await page.evaluate(() => ({
      elements: document.getElementsByTagName("*").length,
      icons: window.perfFixture.iconCalls,
    }));
    return { jsHeapMiB: round(usedSize / 2 ** 20), nodesIncludingDetached: nodes, liveElements: elements,
      jsEventListeners, iconCalls: icons };
  }
  const checkBridge = async () => assert.deepEqual(await page.evaluate(() => window.perfFixture.errors), []);
  const longTasks = async () => {
    const tasks = await page.evaluate(() => window.perfFixture.tasks.splice(0).map((t) => t.duration));
    return { count: tasks.length, totalMs: round(tasks.reduce((a, b) => a + b, 0)), maxMs: round(Math.max(0, ...tasks)) };
  };

  // Count from document navigation to the first frame with a visible card.
  const startup = [];
  for (let i = 0; i <= repetitions; i++) {
    await page.goto(base, { waitUntil: "commit" });
    startup.push(await page.evaluate(async () => {
      const p = window.perfFixture;
      await p.awaitFrame(() => document.querySelector("#clip-1")?.offsetHeight);
      await p.frame();
      return performance.now();
    }));
    await checkBridge();
  }
  report.navigationMs = { first: round(startup[0]), repeat: stats(startup.slice(1)) };
  report.initial = await memory();
  await longTasks();

  // Advance via the actual history scroll listener and wait for each page to render.
  report.pagination = [];
  const checkpoints = quick ? [] : [1000, 10000].filter((n) => n < total);
  for (const end of [...checkpoints, total]) {
    const batch = await page.evaluate(async (end) => {
      const p = window.perfFixture, history = document.querySelector("#history");
      const samples = [];
      let maxCards = 0;
      while (p.lists.at(-1).end < end) {
        const t = performance.now();
        const before = p.lists.length;
        history.scrollTop = history.scrollHeight;
        await p.awaitFrame(() => p.lists.length > before);
        await p.frame();
        samples.push(performance.now() - t);
        const cards = document.querySelectorAll("#cards article");
        maxCards = Math.max(maxCards, cards.length);
        if (!cards.length || cards.length > 40) throw Error("Unexpected virtual card count " + cards.length);
      }
      return { samples, maxCards };
    }, end);
    report.pagination.push({ end, pageMs: stats(batch.samples), maxCards: batch.maxCards,
      memory: await memory(), longTasks: await longTasks() });
  }
  const scroll = await page.evaluate(async () => {
    const p = window.perfFixture, h = document.querySelector("#history");
    const steps = [];
    let gaps = 0;
    h.scrollTop = 0;
    await p.frame(); await p.frame();
    let last = await p.frame();
    for (let i = 0; i < 120; i++) {
      h.scrollTop += 268;
      const now = await p.frame();
      steps.push(now - last);
      last = now;
      const rect = h.getBoundingClientRect();
      if (!document.elementFromPoint(rect.left + 40, rect.top + 40)?.closest(".card")) gaps++;
    }
    return { steps, gaps };
  });
  report.scroll = { frameMs: stats(scroll.steps), over32ms: scroll.steps.filter((d) => d > 32).length,
    missingCardSamples: scroll.gaps, longTasks: await longTasks() };

  // Check for a jump after a background refresh, without inserting or removing anything.
  report.refresh = await page.evaluate(async () => {
    const p = window.perfFixture, h = document.querySelector("#history");
    const first = () => Number([...document.querySelectorAll("#cards article")].find(
      (el) => el.getBoundingClientRect().bottom > h.getBoundingClientRect().top
    )?.dataset.clip);
    h.scrollTop = h.scrollHeight - h.clientHeight - 1000;
    await p.frame(); await p.frame();
    const before = first(), index = p.lists.length, t = performance.now();
    p.emit("history-changed");
    await p.awaitFrame(() => p.lists.length > index);
    await p.frame(); await p.frame();
    const refreshMs = Math.round(performance.now() - t);
    await new Promise((resolve) => setTimeout(resolve, 300));
    return { before, after: first(), refreshMs, requests: p.lists.slice(index) };
  });
  if (report.refresh.before !== report.refresh.after) report.issues.push("Visible history anchor changed after refresh");

  // Prepend enough rows to push the old anchor out of the mounted range.
  // Mock the same ID set again after deletion, including the exact offset.
  report.anchorOffsets = await page.evaluate(async (id) => {
    const p = window.perfFixture, h = document.querySelector("#history");
    const offset = () => document.getElementById("clip-" + id)?.getBoundingClientRect().top - h.getBoundingClientRect().top;
    const offsets = [offset()];
    for (const inserted of [12, 0]) {
      const before = p.lists.length;
      p.inserted = inserted;
      p.emit("history-changed");
      await p.awaitFrame(() => p.lists.length > before);
      await p.frame(); await p.frame();
      offsets.push(offset());
    }
    return offsets;
  }, report.refresh.after);
  if (!report.anchorOffsets.every((value) => Number.isFinite(value) && value === report.anchorOffsets[0]))
    report.issues.push("Visible history offset changed after prepend or removal");

  const typing = await page.evaluate(async (n) => {
    const p = window.perfFixture;
    const latency = [];
    const calls = [];
    for (let i = 0; i < n; i++) {
      const index = p.lists.length;
      const term = "项目记录" + i;
      for (let j = 1; j <= term.length; j++) {
        p.input("query", term.slice(0, j));
        if (j < term.length) await new Promise((r) => setTimeout(r, 20));
      }
      const start = performance.now();
      await p.awaitFrame(() => document.querySelector("#clip-1 .card-text")?.textContent.startsWith(term));
      latency.push(performance.now() - start);
      calls.push(p.lists.length - index);
    }
    return { latency, calls };
  }, repetitions);
  report.search = { lastInputToResultMs: stats(typing.latency), callsPerQuery: stats(typing.calls),
    memory: await memory(), longTasks: await longTasks() };

  report.sourceLists = [];
  for (const size of sizes) {
    await page.evaluate(async (size) => {
      const p = window.perfFixture;
      p.sources = size;
      p.emit("panel-shown");
      await p.frame(); await p.frame();
    }, size);
    await longTasks();
    const menu = await page.evaluate(async ({ size, repetitions }) => {
      const p = window.perfFixture;
      const open = [], search = [], close = [];
      let nodes;
      const now = () => performance.now();
      const time = (arr, fn) => {
        const start = now();
        fn();
        document.querySelector("#context").getBoundingClientRect();
        arr.push(now() - start);
      };
      for (let i = 0; i < repetitions; i++) {
        await p.frame();
        time(open, () => document.querySelector("#source-control").click());
        if (!i) nodes = document.querySelector("#context").querySelectorAll("*").length;
        await p.frame();
        time(search, () => p.input("source-search", "示例应用 00009"));
        if (document.querySelectorAll(".source-options button:not(.hidden)").length !== 1)
          throw Error("Source filter mismatch for " + size);
        await p.frame();
        time(close, () => document.querySelector(".source-done").click());
      }
      await p.frame(); await p.frame();
      return { open, search, close, nodes };
    }, { size, repetitions });
    report.sourceLists.push({ size, nodes: menu.nodes, openSyncMs: stats(menu.open), filterSyncMs: stats(menu.search),
      closeSyncMs: stats(menu.close), longTasks: await longTasks(), afterClose: await memory() });
  }
  if (!quick) {
    // Delayed icon retries can keep detached nodes alive transiently. Force GC
    // after this known retry window as well as immediately after each action.
    await page.waitForTimeout(10500);
    report.afterIconExpiry = await memory();
  }
  // Exercise the whole logical list, including items not initially mounted.
  const size = sizes.at(-1);
  await page.click("#source-control");
  const activeSource = () => page.evaluate(() => document.activeElement.dataset.option);
  const rowId = (i) => "com.example.app" + i;
  await page.keyboard.press("ArrowDown");
  assert.equal(await activeSource(), rowId(0));
  await page.keyboard.press("End");
  assert.equal(await activeSource(), rowId(size - 1));
  await page.keyboard.press("ArrowUp");
  assert.equal(await activeSource(), rowId(size - 2));
  await page.keyboard.press("Tab");
  assert.equal(await activeSource(), rowId(size - 1));
  await page.keyboard.press("Space");
  const list = page.locator(".source-options");
  const last = list.locator('[data-option="' + rowId(size - 1) + '"]');
  assert.equal(await last.getAttribute("aria-pressed"), "true");
  assert.equal(await last.locator("..").getAttribute("aria-posinset"), String(size));
  assert.equal(await last.locator("..").getAttribute("aria-setsize"), String(size));
  await page.keyboard.press("Home");
  assert.equal(await page.evaluate(() => document.activeElement.classList.contains("source-done")), true);
  await list.evaluate((el) => { el.scrollTop = 0; });
  await list.locator('[data-option="' + rowId(0) + '"]').waitFor();
  assert.ok((await list.locator("button").count()) < 32);
  assert.equal(await last.count(), 0);
  await list.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await last.waitFor();
  assert.equal(await last.getAttribute("aria-pressed"), "true");
  await page.fill("#source-search", "示例应用 00009");
  assert.equal(await list.locator("button").count(), 1);
  await page.keyboard.press("ArrowDown");
  assert.equal(await activeSource(), rowId(9));
  await page.keyboard.press("Escape");
  await checkBridge();
  await page.goto(base + "?pane=settings");
  await page.waitForSelector("#settings-help");
  const guide = async (n) => page.evaluate(async (n) => {
    const p = window.perfFixture;
    const samples = [];
    for (let i = 0; i < n; i++) {
      const start = performance.now();
      document.querySelector("#settings-help").click();
      document.querySelector("#open-guide").click();
      await p.frame();
      samples.push(performance.now() - start);
      for (let j = 0; j < 3; j++) document.querySelector("#guide-next").click();
      document.querySelector("#guide-skip").click();
      await p.frame();
      if (document.querySelector("#guide") || !document.querySelector("#settings-form #record-shortcut"))
        throw Error("Guide did not restore the recorder");
    }
    return samples;
  }, n);
  await guide(2);
  const baseline = await memory();
  await longTasks();
  const samples = await guide(quick ? 3 : 50);
  report.guide = { baseline, openFrameMs: stats(samples), after: await memory(), longTasks: await longTasks() };
  await checkBridge();
  assert.deepEqual(errors, []);
  console.log(JSON.stringify(report, null, 2));
  if (process.argv.includes("--strict") && report.issues.length) process.exitCode = 1;
} finally {
  await browser?.close();
  await server.close();
}
