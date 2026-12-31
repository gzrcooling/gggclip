// Vite's built settings page in a disposable browser context. Tauri calls,
// native events and the backing settings store are simulated in full.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { preview } from "vite";

function installFixture() {
  const key = "shortcut-check";
  const defaults = {
    shortcut: "Control+Shift+KeyV",
    mouseShortcut: "",
    capture: true,
    autoPaste: true,
    retentionDays: 30,
    alwaysOnTop: false,
    recentUse: false,
    placement: "cursor",
    cardSource: true,
    cardTime: true,
    cardKind: true,
    cardPin: true,
    cardCurrent: true,
    cardAi: true,
    cardDetails: true,
    ocr: false,
    ocrLanguage: "eng",
    sharing: false,
    shareMinutes: 15,
    sharePort: 0,
    shareQr: true,
    shareCopy: true,
    shareExternal: false,
    model: {
      enabled: false,
      url: "http://127.0.0.1:11434/v1",
      model: "",
      cloudConsent: false,
      allowSearch: false,
      sendImages: false,
    },
  };
  const settings = () => JSON.parse(localStorage.getItem(key)) ?? defaults;
  const callbacks = new Map(),
    listeners = new Map();
  let serial = 0;
  window.recordingCalls = [];
  window.checkedShortcuts = [];
  window.saveAttempts = [];
  const conflicts = {
    Mouse2: "中键已用于钉住和回收卡片",
    "Control+Enter": "此组合已用于打开链接",
    "Command+Enter": "此组合已用于打开链接",
    "Control+KeyC": "此组合已用于复制",
    "Command+KeyC": "此组合已用于复制",
    "Control+Mouse0": "此组合已用于多选卡片",
    "Command+Mouse0": "此组合已用于多选卡片",
  };
  window.emit = (name, payload) => {
    for (const fn of listeners.get(name)?.values() ?? []) fn({ event: name, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener(name, id) {
      listeners.get(name)?.delete(id);
    },
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "settings" }, currentWebview: { label: "settings" } },
    transformCallback(fn) {
      callbacks.set(++serial, fn);
      return serial;
    },
    unregisterCallback(id) {
      callbacks.delete(id);
    },
    async invoke(name, args = {}) {
      switch (name) {
        case "plugin:event|listen":
          if (!listeners.has(args.event)) listeners.set(args.event, new Map());
          listeners.get(args.event).set(args.handler, callbacks.get(args.handler));
          return args.handler;
        case "plugin:event|unlisten":
          listeners.get(args.event)?.delete(args.eventId);
          return;
        case "app_icon":
          return new ArrayBuffer(0);
        case "share_network":
          return "192.0.2.1";
        case "accessibility_granted":
          return true;
        case "autostart_enabled":
          return false;
        case "check_shortcut":
          window.checkedShortcuts.push(structuredClone(args));
          if (conflicts[args.value]) throw conflicts[args.value];
          return;
        case "snapshot":
          return {
            settings: structuredClone(settings()),
            categories: [],
            wayland: false,
            accessibility: true,
            captureError: null,
            shortcutError: conflicts[settings().shortcut] ?? null,
            mouseShortcutError: conflicts[settings().mouseShortcut] ?? null,
            mouseRegistered: !conflicts[settings().mouseShortcut],
            credentialError: null,
            hasApiKey: false,
            appending: false,
            appendId: null,
            appendUntil: null,
            smart: { model: "", modelDone: 0, modelTotal: 0, ocr: "", ocrDone: 0, ocrTotal: 0, retryAt: null },
          };
        case "set_recording":
          window.recordingCalls.push({ active: args.active, kind: args.kind });
          return;
        case "save_settings": {
          window.saveAttempts.push(structuredClone(args.settings));
          if (window.rejectNext) {
            window.rejectNext = false;
            throw new Error("模拟快捷键注册冲突");
          }
          const next = { ...settings(), ...args.settings };
          localStorage.setItem(key, JSON.stringify(next));
          window.emit("settings-changed", structuredClone(next));
          return;
        }
        default:
          return null;
      }
    },
  };
}

const server = await preview({ preview: { host: "127.0.0.1", port: 0, open: false } });
let browser;
try {
  browser = await chromium.launch({ channel: process.env.GGGCLIP_BROWSER || "chrome", headless: true });
  for (const [platform, agent] of [
    ["windows", "Windows NT 10.0; Win64; x64"],
    ["linux", "X11; Linux x86_64"],
    ["mac", "Macintosh; Intel Mac OS X 10_15_7"],
  ]) {
    const context = await browser.newContext({
      userAgent: "Mozilla/5.0 (" + agent + ") AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36",
      locale: "zh-CN",
      viewport: { width: 570, height: 650 },
    });
    await context.addInitScript(installFixture);
    const errors = [];
    let page;
    const q = (selector) => page.locator(selector);
    const fields = async (shortcut, mouseShortcut) => {
      assert.equal(await q("#pref-shortcut").inputValue(), shortcut, platform + " keyboard shortcut");
      assert.equal(await q("#pref-mouse").inputValue(), mouseShortcut, platform + " mouse shortcut");
    };
    async function reopen(key, mouse) {
      await page?.close();
      page = await context.newPage();
      page.on("pageerror", (error) => errors.push(String(error)));
      page.setDefaultTimeout(4000);
      await page.goto(server.resolvedUrls.local[0] + "?pane=settings");
      await q("#record-shortcut").waitFor();
      await q("#record-mouse").waitFor();
      await fields(key, mouse);
      assert.deepEqual(await page.evaluate(() => window.saveAttempts), []);
    }
    async function patch(expected, action, reject = false) {
      const checks = await page.evaluate(() => window.checkedShortcuts.length);
      const count = await page.evaluate((reject) => {
        window.rejectNext = reject;
        return window.saveAttempts.length;
      }, reject);
      await action();
      await page.waitForFunction((n) => window.saveAttempts.length > n, count);
      if (reject)
        await page
          .getByText(/模拟快捷键注册冲突/)
          .first()
          .waitFor();
      const value = expected.shortcut || expected.mouseShortcut;
      assert.deepEqual(
        await page.evaluate((n) => window.checkedShortcuts.slice(n), checks),
        value ? [{ kind: expected.shortcut ? "keyboard" : "mouse", value }] : [],
        "only new keyboard and mouse bindings require validation"
      );
      assert.deepEqual(
        await page.evaluate((n) => window.saveAttempts.slice(n), count),
        [expected],
        platform + " must patch one field"
      );
    }
    async function record(kind, value, button) {
      const selector = kind === "keyboard" ? "#record-shortcut" : "#record-mouse";
      const before = await page.evaluate(() => window.recordingCalls.length);
      await q(selector).click();
      await page.waitForFunction((n) => window.recordingCalls.length > n, before);
      assert.deepEqual(await page.evaluate(() => window.recordingCalls.at(-1)), { active: true, kind });
      if (platform === "mac") {
        await page.evaluate((input) => window.emit("shortcut-recorded", input), { kind, value });
      } else if (!value) {
        await page.keyboard.press("Escape");
      } else if (kind === "keyboard") {
        await page.keyboard.press(value);
      } else {
        // Playwright's mouse API only exposes left, middle and right.
        await q(selector).evaluate((target, { button, value }) => {
          for (const type of ["mousedown", "mouseup"]) {
            target.dispatchEvent(
              new MouseEvent(type, {
                button,
                ctrlKey: value.includes("Control+"),
                buttons: type === "mousedown" ? 1 << button : 0,
                bubbles: true,
                cancelable: true,
              })
            );
          }
        }, { button, value });
      }
      await page.waitForFunction((n) => window.recordingCalls.length > n + 1, before);
      await page.waitForFunction((selector) => !document.querySelector(selector).disabled, selector);
      assert.deepEqual(await page.evaluate((n) => window.recordingCalls.slice(n), before), [
        { active: true, kind },
        { active: false, kind },
      ]);
    }

    const key = platform === "mac" ? "Command+Shift+KeyK" : "Control+Shift+Tab";
    const modifier = platform === "mac" ? "Command" : "Control";
    const copy = modifier + "+KeyC";
    const middleReason = "中键已用于钉住和回收卡片";
    await reopen("Control+Shift+KeyV", "");
    assert.ok(await q("#mouse-middle").isDisabled());
    assert.equal(await q("#mouse-middle").getAttribute("title"), middleReason);
    assert.match(await q("#shortcut-note").textContent(), /中键已用于钉住和回收卡片/);
    await patch({ shortcut: key }, () => record("keyboard", key));
    await patch({ mouseShortcut: "Mouse3" }, () => record("mouse", "Mouse3", 3));
    await reopen(key, "Mouse3");
    await patch({ mouseShortcut: "Mouse4" }, () => record("mouse", "Mouse4", 4));
    await reopen(key, "Mouse4");
    await record("keyboard", "");
    await record("mouse", "");
    assert.deepEqual(await page.evaluate(() => window.saveAttempts), [], "cancel must not save");
    assert.deepEqual(await page.evaluate(() => window.checkedShortcuts), []);
    await fields(key, "Mouse4");
    for (const [kind, value, button, reason] of [
      ["keyboard", copy, undefined, "此组合已用于复制"],
      ["keyboard", modifier + "+Enter", undefined, "此组合已用于打开链接"],
      ["mouse", "Mouse2", 1, middleReason],
      ["mouse", modifier + "+Mouse0", 0, "此组合已用于多选卡片"],
    ]) {
      await record(kind, value, button);
      assert.deepEqual(await page.evaluate(() => window.checkedShortcuts.at(-1)), { kind, value });
      assert.equal(await q("#shortcut-note").textContent(), reason);
      assert.ok(await q("#shortcut-note.shortcut-error").isVisible());
      assert.deepEqual(await page.evaluate(() => window.saveAttempts), [], "conflicts must be rejected before saving");
      await fields(key, "Mouse4");
    }
    // A fresh settings window must also retain the old bindings.
    await reopen(key, "Mouse4");
    const conflict = platform === "mac" ? "Command+Alt+KeyH" : "Control+Alt+Home";
    await patch({ shortcut: conflict }, () => record("keyboard", conflict), true);
    assert.equal(await q("#shortcut-note").textContent(), "模拟快捷键注册冲突");
    await fields(key, "Mouse4");
    await patch({ mouseShortcut: "Mouse3" }, () => q("#mouse-side-1").click(), true);
    await fields(key, "Mouse4");
    await patch({ mouseShortcut: "Mouse3" }, () => q("#mouse-side-1").click());
    await patch({ mouseShortcut: "Mouse4" }, () => q("#mouse-side-2").click());
    await patch({ capture: false }, () => q("label:has(#pref-capture)").click());
    await reopen(key, "Mouse4");
    assert.equal(await q("#pref-capture").isChecked(), false);
    await patch({ shortcut: "" }, () => q("#pref-clear-shortcut").click());
    await reopen("", "Mouse4");
    await patch({ shortcut: key }, () => record("keyboard", key));
    await patch({ mouseShortcut: "" }, () => q("#pref-clear-mouse").click());
    await reopen(key, "");

    // Existing conflicts remain visible until the user clears or replaces them.
    await page.evaluate((shortcut) => {
      const old = JSON.parse(localStorage.getItem("shortcut-check"));
      localStorage.setItem("shortcut-check", JSON.stringify({ ...old, shortcut, mouseShortcut: "Mouse2" }));
    }, copy);
    await reopen(copy, "Mouse2");
    assert.ok(await q("#mouse-warning").isVisible());
    assert.equal(await q("#mouse-warning").getAttribute("title"), middleReason);
    assert.ok(await q("#shortcut-warning").isVisible());
    assert.equal(await q("#shortcut-warning").getAttribute("title"), "此组合已用于复制");
    assert.equal(await q("#shortcut-note").textContent(), middleReason);
    await patch({ mouseShortcut: "" }, () => q("#pref-clear-mouse").click());
    await fields(copy, "");
    assert.equal(await q("#shortcut-note").textContent(), "此组合已用于复制");
    await patch({ shortcut: key }, () => record("keyboard", key));
    await fields(key, "");
    assert.equal(await q(".shortcut-warning:not(.hidden), #shortcut-note.shortcut-error").count(), 0);
    assert.deepEqual(errors, []);
    console.log(platform + " shortcut settings passed.");
    await context.close();
  }
} finally {
  await browser?.close();
  await server.close();
}
