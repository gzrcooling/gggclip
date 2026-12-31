import rotate from "lucide/icons/rotate-ccw.svg?raw";
import { buildDemo, demoTopics, type DemoOptions } from "./guide-scenes";
import { chinese } from "./i18n";
import { esc, icon } from "./ui";
import "./guide-player.css";

const t = (zh: string, en: string) => chinese ? zh : en;
const play = t("播放演示", "Play demo"), pause = t("暂停演示", "Pause demo"), replay = t("重播", "Replay");
const beatMs = 3800;
const landscape = `
  <path fill="var(--demo-hill)" d="M0 94 Q95 20 238 108 T520 37V166H0Z"/>
  <path fill="var(--demo-wave)" d="M0 129 C175 190 280 11 520 115V166H0Z"/>
  <path fill="none" stroke="var(--demo-glint)" d="M0 119 C175 180 280 1 520 105"/>`;

// Animate only the transforms of moving layers. No external media, clipboard
// read, real window or system input is involved in any demonstration.
function drawScene(stage: HTMLElement, scene: ReturnType<typeof buildDemo>) {
  stage.innerHTML = `<svg viewBox="0 0 520 166">${landscape}
    ${scene.layers.map(layer => `<g class="demo-layer">${layer.art}</g>`).join("")}
    </svg>`;
  const groups = stage.querySelectorAll<SVGGElement>(".demo-layer");
  const renderers = scene.layers.map(({ frames }, index) => {
    const group = groups[index];
    let lastTime = -1;
    return (time: number) => {
      const end = frames.at(-1)![0];
      const at = Math.min(end, Math.max(frames[0][0], time));
      if (at === lastTime) return;
      lastTime = at;
      let i = 0;
      while (i + 1 < frames.length && at >= frames[i + 1][0]) i++;
      const [a, x, y, scale = 1, opacity = 1] = frames[i];
      const [b, x2, y2, scale2 = 1, opacity2 = 1] = frames[i + 1] ?? frames[i];
      const f = a === b ? 0 : (at - a) / (b - a);
      const ease = f * f * (3 - 2 * f);
      const mix = (v: number, w: number) => v + ease * (w - v);
      group.setAttribute("transform", `translate(${mix(x, x2)} ${mix(y, y2)}) scale(${mix(scale, scale2)})`);
      group.setAttribute("opacity", String(mix(opacity, opacity2)));
    };
  });
  return (time: number) => renderers.forEach(render => render(time));
}

export function mountDemo(host: HTMLElement, topics: readonly string[], options: () => DemoOptions = () => ({})) {
  const root = document.createElement("div");
  root.className = "demo-player";
  root.setAttribute("role", "group");
  root.setAttribute("aria-label", t("操作演示", "Demonstration"));
  root.innerHTML = `
    ${topics.length > 1 ? `<div class="demo-topics">${topics.map(id => {
      const [glyph, name] = demoTopics[id];
      return `<button type="button" data-demo-topic="${id}">${icon(glyph)}${name}</button>`;
    }).join("")}</div>` : ""}
    <div class="demo-stage" aria-hidden="true"></div>
    <div class="demo-progress"></div>
    <div class="demo-controls">
      <button type="button" class="demo-toggle"></button>
      <button type="button" class="demo-replay" aria-label="${replay}" title="${replay}">${rotate}</button>
      <span class="demo-number" aria-hidden="true"></span>
      <p class="demo-caption"></p>
    </div>`;
  host.replaceChildren(root);
  const stage = root.querySelector<HTMLElement>(".demo-stage")!;
  const progress = root.querySelector<HTMLElement>(".demo-progress")!;
  const caption = root.querySelector<HTMLElement>(".demo-caption")!;
  const number = root.querySelector<HTMLElement>(".demo-number")!;
  const toggle = root.querySelector<HTMLButtonElement>(".demo-toggle")!;
  const buttons = root.querySelectorAll<HTMLButtonElement>("[data-demo-topic]");
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const life = new AbortController();
  let playing = !reduced.matches;
  let visible = true;
  let frame = 0;
  let last = 0;
  const still = .88;
  let position = 0;
  let topic = topics[0];
  let captions: string[];
  let bars: HTMLButtonElement[];
  let render: (time: number) => void;

  function paint() {
    const index = Math.min(captions.length - 1, Math.floor(position));
    if (root.dataset.beat !== String(index + 1)) {
      root.dataset.beat = String(index + 1);
      number.textContent = `${index + 1}/${captions.length}`;
      caption.textContent = captions[index];
      bars.forEach((bar, i) => {
        bar.setAttribute("aria-current", i === index ? "step" : "false");
        bar.style.setProperty("--played", String(Number(i < index)));
      });
    }
    bars[index].style.setProperty("--played", String(position - index));
    render(position);
  }
  function tick(time: number) {
    if (last) position = Math.min(captions.length, position + Math.min(100, time - last) / beatMs);
    last = time;
    paint();
    if (position >= captions.length) {
      // Play through this chapter once. Only the user can change setup steps.
      const next = topics[topics.indexOf(topic) + 1];
      if (next && !progress.contains(document.activeElement) && !reduced.matches) {
        select(next);
      } else {
        playing = false;
        sync();
      }
    } else frame = requestAnimationFrame(tick);
  }
  function sync() {
    cancelAnimationFrame(frame);
    last = 0;
    const label = playing ? pause : position >= captions.length ? replay : play;
    root.dataset.playing = String(playing);
    toggle.title = label;
    toggle.setAttribute("aria-label", label);
    toggle.innerHTML = icon(playing ? "pause" : "play");
    if (playing && visible && !document.hidden && (!document.getElementById("feature-manual") || root.closest("#feature-manual"))) frame = requestAnimationFrame(tick);
  }
  function select(id: string, preserve = false) {
    const settings = options();
    topic = id;
    const scene = buildDemo(topic, { autoPaste: true, restore: true, ...settings });
    root.dataset.topicId = topic;
    buttons.forEach(btn => btn.setAttribute("aria-pressed", String(btn.dataset.demoTopic === id)));
    captions = scene.captions;
    delete root.dataset.beat;
    render = drawScene(stage, scene);
    progress.innerHTML = captions.map((line, i) => `<button class="demo-beat" type="button"
      aria-label="${i + 1}. ${esc(line)}" title="${esc(line)}"></button>`).join("");
    bars = Array.from(progress.querySelectorAll("button"));
    bars.forEach((bar, i) => {
      bar.onclick = () => {
        position = i + (playing ? 0 : still);
        paint();
      };
    });
    if (!preserve) position = playing ? 0 : still;
    paint();
    sync();
  }

  buttons.forEach(btn => {
    btn.onclick = () => {
      if (position >= captions.length) playing = !reduced.matches;
      select(btn.dataset.demoTopic!);
    };
  });
  toggle.onclick = () => {
    if (position >= captions.length) position = 0;
    playing = !playing;
    sync();
  };
  root.querySelector<HTMLButtonElement>(".demo-replay")!.onclick = () => {
    playing = true;
    select(topic);
  };

  // A live preference or the native recorder may change the illustrated gesture.
  host.addEventListener("demo-refresh", () => select(topic, true), { signal: life.signal });
  document.addEventListener("visibilitychange", sync, { signal: life.signal });
  document.addEventListener("manual-visibility", sync, { signal: life.signal });
  reduced.addEventListener("change", () => {
    if (reduced.matches) {
      playing = false;
      position = Math.min(Math.floor(position) + still, captions.length);
      paint();
      sync();
    }
  }, { signal: life.signal });
  const observer = new IntersectionObserver(([entry]) => {
    if (life.signal.aborted) return;
    visible = entry.isIntersecting;
    sync();
  });
  select(topic);
  observer.observe(stage);
  return () => {
    life.abort();
    observer.disconnect();
    cancelAnimationFrame(frame);
    root.remove();
  };
}
