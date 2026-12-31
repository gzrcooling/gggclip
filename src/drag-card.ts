// The system drag image must be independent of WebView clipping and the
// category hover transform. Snapshot the full card, never the screen.
const properties = `
  box-sizing display position inset width height min-width min-height
  flex flex-direction justify-content align-items gap overflow margin padding
  color background-color border border-radius font-family font-size font-weight
  font-variant-numeric line-height white-space overflow-wrap text-overflow
  vertical-align stroke-width -webkit-line-clamp -webkit-box-orient
`
  .trim()
  .split(/\s+/);

// The local animation and the OS drag bitmap share the same geometry.
// The front card and pointer hotspot stay in place as the stack grows.
const step = 6;
export function stackOffsets(count: number) {
  return count > 2 ? [step * 2, step] : count === 2 ? [step] : [];
}

// Draw the same high-contrast corner badge for the live pile and the
// native drag image. The padding also accommodates the white rim and shadow.
export const badgeInset = 14;
export function countBadge(count: number) {
  if (count < 2) return;
  const canvas = document.createElement("canvas");
  const width = 40 + (String(count).length - 1) * 10;
  const height = 40;
  canvas.className = "drag-count";
  canvas.setAttribute("aria-label", String(count));
  canvas.width = width * 3;
  canvas.height = height * 3;
  canvas.style.width = `${width}px`;
  canvas.style.height = `${height}px`;
  canvas.style.left = canvas.style.top = `${-badgeInset}px`;
  const ctx = canvas.getContext("2d")!;
  ctx.scale(3, 3);
  ctx.shadowColor = "rgba(28, 33, 60, .32)";
  ctx.shadowBlur = 8;
  ctx.shadowOffsetY = 4;
  ctx.beginPath();
  ctx.arc(width - 20, 20, 15, -Math.PI / 2, Math.PI / 2);
  ctx.arc(20, 20, 15, Math.PI / 2, Math.PI * 1.5);
  ctx.closePath();
  ctx.fillStyle = "#db2546";
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.lineWidth = 2.5;
  ctx.strokeStyle = "#fff";
  ctx.stroke();
  ctx.font = "bold 17px system-ui, sans-serif";
  ctx.fillStyle = "#fff";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(String(count), width / 2, 20);
  return canvas;
}

export function reserveBadge(card: HTMLElement, badge: HTMLCanvasElement) {
  const order = card.querySelector<HTMLElement>(".selection-order");
  if (!order) return;
  order.style.visibility = "hidden";
  order.style.width = `${badge.width / 3 - 22}px`;
  const meta = card.querySelector<HTMLElement>(".card-meta");
  if (meta) meta.style.marginLeft = "auto";
}

type Media = HTMLCanvasElement | HTMLImageElement;

// WebKit can return an incomplete first frame for images nested in an SVG.
// Composite already decoded thumbnails, video frames and app icons directly.
function mediaLayer(node: Media, bounds: DOMRect) {
  const image = node instanceof HTMLImageElement;
  const w = image ? node.naturalWidth : node.width;
  const h = image ? node.naturalHeight : node.height;
  const { left, top, width, height } = node.getBoundingClientRect();
  const x = left - bounds.left;
  const y = top - bounds.top;
  const cover = getComputedStyle(node).objectFit === "cover";
  const radius = parseFloat(getComputedStyle(node.parentElement!).borderRadius);
  return (ctx: CanvasRenderingContext2D) => {
    if (!w || !h || !width || !height) return;
    const scale = (cover ? Math.max : Math.min)(width / w, height / h);
    ctx.save();
    ctx.beginPath();
    if (radius && ctx.roundRect) ctx.roundRect(x, y, width, height, radius);
    else ctx.rect(x, y, width, height);
    ctx.clip();
    ctx.drawImage(node, x + (width - w * scale) / 2, y + (height - h * scale) / 2, w * scale, h * scale);
    ctx.restore();
  };
}

export async function cardPreview(
  card: HTMLElement,
  offsetX: number,
  offsetY: number,
  count: number,
  badge?: HTMLCanvasElement
) {
  const bounds = card.getBoundingClientRect();
  const copy = card.cloneNode(true) as HTMLElement;
  const originals = [card, ...card.querySelectorAll<HTMLElement | SVGSVGElement>("*")];
  const layers: ReturnType<typeof mediaLayer>[] = [];
  const nodes = [copy, ...copy.querySelectorAll<HTMLElement | SVGSVGElement>("*")];
  for (const [i, node] of nodes.entries()) {
    const original = originals[i];
    if (!(node instanceof HTMLElement || node instanceof SVGSVGElement)) continue;
    // Only visible content and styles belong in the in-memory image.
    for (const attr of node.getAttributeNames()) {
      if (attr.startsWith("data-") || attr.startsWith("aria-") || attr === "id") node.removeAttribute(attr);
    }
    const style = getComputedStyle(original);
    for (const key of properties) node.style.setProperty(key, style.getPropertyValue(key));
    if (original instanceof HTMLImageElement || original instanceof HTMLCanvasElement) {
      node.removeAttribute("src");
      node.style.visibility = "hidden";
      if (style.opacity !== "0") layers.push(mediaLayer(original, bounds));
    }
  }
  if (badge) reserveBadge(copy, badge);
  const inset = badge ? badgeInset : 0;
  // Use the unscaled card's geometry, even if it was grabbed near a corner.
  const offsets = stackOffsets(count);
  const extra = offsets[0] ?? 0;
  const width = Math.min(1600, bounds.width + extra + inset);
  const ratio = width / (bounds.width + extra + inset);
  const height = (bounds.height + extra + inset) * ratio;
  const scale = /Mac/.test(navigator.userAgent)
    ? 2
    : /Windows/.test(navigator.userAgent)
      ? Math.min(3, Math.max(1, devicePixelRatio))
      : 1;
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("无法绘制拖动卡片");
  const content = new XMLSerializer()
    .serializeToString(copy)
    .replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\ufffe\uffff]/g, "");
  // WebKit does not reliably scale foreignObject with an SVG viewBox.
  // Apply the very same CSS-to-pixel transform to content and media.
  const sx = canvas.width / (bounds.width + extra + inset);
  const sy = canvas.height / (bounds.height + extra + inset);
  ctx.translate(inset * sx, inset * sy);
  if (offsets.length) {
    const style = getComputedStyle(card);
    ctx.save();
    ctx.scale(sx, sy);
    ctx.fillStyle = style.getPropertyValue("--paper").trim();
    ctx.strokeStyle = style.getPropertyValue("--control-border").trim();
    ctx.shadowColor = "rgba(25,46,83,.12)";
    ctx.shadowBlur = 5 * scale;
    for (const offset of offsets) {
      ctx.beginPath();
      const start = offset + 0.5;
      if (ctx.roundRect)
        ctx.roundRect(start, start, bounds.width - 1, bounds.height - 1, parseFloat(style.borderRadius));
      else ctx.rect(start, start, bounds.width - 1, bounds.height - 1);
      ctx.fill();
      ctx.stroke();
    }
    ctx.restore();
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${canvas.width}" height="${canvas.height}">
    <foreignObject width="100%" height="100%">
      <div xmlns="http://www.w3.org/1999/xhtml" style="transform-origin:top left;transform:scale(${sx},${sy});width:${bounds.width}px;height:${bounds.height}px">${content}</div>
    </foreignObject>
  </svg>`;
  const image = new Image();
  await new Promise<void>((resolve, reject) => {
    image.onload = () => resolve();
    image.onerror = () => reject(new Error("无法生成拖动卡片"));
    image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
  });
  ctx.drawImage(image, 0, 0);
  ctx.scale(sx, sy);
  for (const layer of layers) layer(ctx);
  if (badge) ctx.drawImage(badge, -inset, -inset, badge.width / 3, badge.height / 3);
  return {
    png: canvas.toDataURL().split(",")[1],
    width,
    height,
    offsetX: Math.min((offsetX + inset) * ratio, width),
    offsetY: Math.min((offsetY + inset) * ratio, height),
  };
}
