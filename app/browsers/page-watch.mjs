// What is put in the page to tell apart what the web did from what the browser,
// or the robot that drives it, did with it.

/**
 * Notes every fill of every canvas: its color, and whether it covers the two
 * points the journey looks at. `isPointInPath` asks the path and not the
 * pixels, so it answers also where a canvas cannot be read.
 */
export const watchCanvas = `(() => {
  const calls = new WeakMap();
  window.__fills = (canvas) => calls.get(canvas) ?? [];
  const proto = CanvasRenderingContext2D.prototype;
  for (const name of ["fillRect", "fill"]) {
    const real = proto[name];
    proto[name] = function (...all) {
      const { width, height } = this.canvas;
      let path = all[0];
      if (name === "fillRect") (path = new Path2D()).rect(...all);
      const covers = (x, y) => path instanceof Path2D && this.isPointInPath(path, width * x, height * y);
      calls.set(this.canvas, [...window.__fills(this.canvas), { name, color: this.fillStyle, alpha: this.globalAlpha, size: [width, height], square: covers(0.3, 0.7), paper: covers(0.9, 0.1) }]);
      return real.apply(this, all);
    };
  }
  return true;
})()`;

/** The two points of a canvas, or why they cannot be read. */
export const pixelsOf = (canvas) => `((canvas) => {
  const at = (x, y) => [...canvas.getContext("2d").getImageData(Math.floor(canvas.width * x), Math.floor(canvas.height * y), 1, 1).data];
  try { return { square: at(0.3, 0.7), paper: at(0.9, 0.1) }; } catch (error) { return { unreadable: String(error) }; }
})(${canvas})`;

/** A canvas with nothing of ours: a black square on white, left on the page. */
export const looseCanvas = `(() => {
  const canvas = document.body.appendChild(document.createElement("canvas"));
  canvas.id = "loose";
  canvas.width = canvas.height = 360;
  canvas.style.cssText = "position:fixed;left:0;bottom:0;z-index:9999;width:120px;outline:4px solid red";
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, 360, 360);
  ctx.fillStyle = "#000000";
  ctx.fillRect(36, 144, 180, 180);
  return true;
})()`;

/** Notes the keys that reach the page, and where they fall. */
export const watchKeys = `(() => {
  if (window.__keys) window.__keys.length = 0;
  else {
    window.__keys = [];
    addEventListener("keydown", (e) => window.__keys.push({ key: e.key, in: e.target?.name ?? e.target?.tagName }), true);
  }
  return true;
})()`;
