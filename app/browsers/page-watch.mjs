// What a PDF goes through in a browser, one thing at a time, so that a single
// run on a Mac says which of them breaks. Nothing here is a check: it writes
// down what it saw (`<browser>-pdf-probe.json`).
//
// `watchCanvas` goes in before the PDF is asked for. It notes the animation
// frames and each fill, with the color and the matrix it had: a square that was
// painted in the wrong color and one that was never painted look the same.
export const watchCanvas = `(() => {
  const seen = (window.__canvas = { frames: 0, asked: 0, calls: [] });
  const frame = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) => { seen.asked += 1; return frame((at) => { seen.frames += 1; callback(at); }); };
  const proto = CanvasRenderingContext2D.prototype;
  for (const name of ["fillRect", "fill", "getImageData"]) {
    const real = proto[name];
    proto[name] = function (...all) {
      const { a, b, c, d, e, f } = this.getTransform();
      if (seen.calls.length < 200) seen.calls.push({ name, at: Math.round(performance.now()), color: this.fillStyle, alpha: this.globalAlpha, op: this.globalCompositeOperation, matrix: [a, b, c, d, e, f], size: [this.canvas.width, this.canvas.height], args: all.map((one) => (typeof one === "object" ? one.constructor.name : one)) });
      return real.apply(this, all);
    };
  }
  return true;
})()`;

/** Runs in the page; leaves its answer in `window.__probe`. */
async function inPage(pdfText, pdfUrl) {
  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  const inTime = (promise, ms) => Promise.race([promise, wait(ms).then(() => { throw new Error(`nothing in ${ms} ms`); })]);
  const answer = { canvases: {}, renders: {} };
  const look = async (canvas) => {
    const ctx = canvas.getContext("2d");
    const at = (x, y) => [...ctx.getImageData(x * canvas.width, y * canvas.height, 1, 1).data];
    const first = { square: at(0.3, 0.7), paper: at(0.9, 0.1) };
    await wait(200);
    return { first, later: { square: at(0.3, 0.7), paper: at(0.9, 0.1) }, image: canvas.toDataURL() };
  };
  const canvasOf = ({ attached, settings }) => {
    const canvas = document.createElement("canvas");
    if (attached) {
      canvas.style.cssText = "position:fixed;left:0;top:0;z-index:9999;width:60px";
      document.body.append(canvas);
    }
    return [canvas, canvas.getContext("2d", settings)];
  };

  let frames = 0;
  const count = () => { frames += 1; requestAnimationFrame(count); };
  requestAnimationFrame(count);
  await wait(1000);
  answer.page = { framesInASecond: frames, visibility: document.visibilityState, focused: document.hasFocus(), ratio: devicePixelRatio, agent: navigator.userAgent, screen: [screen.width, screen.height, screen.colorDepth] };

  // The same strokes pdf.js gives, without pdf.js.
  const square = () => { const path = new Path2D(); path.moveTo(20, 20); path.lineTo(120, 20); path.lineTo(120, 120); path.lineTo(20, 120); path.closePath(); return path; };
  const strokes = {
    "black rect": (ctx) => { ctx.fillStyle = "#000000"; ctx.fillRect(36, 144, 180, 180); },
    "as pdf.js, black": (ctx) => { ctx.save(); ctx.fillStyle = "#000000"; ctx.transform(1.8, 0, 0, -1.8, 0, 360); ctx.fillStyle = "#000000"; ctx.fill(square()); ctx.restore(); },
    "as pdf.js, blue": (ctx) => { ctx.save(); ctx.fillStyle = "#000000"; ctx.transform(1.8, 0, 0, -1.8, 0, 360); ctx.fillStyle = "#0000ff"; ctx.fill(square()); ctx.restore(); },
  };
  for (const [name, draw] of Object.entries(strokes)) {
    for (const [how, settings, readBefore] of [["plain", undefined, false], ["read before", undefined, true], ["software", { willReadFrequently: true }, false]]) {
      const [canvas, ctx] = canvasOf({ attached: true, settings });
      if (readBefore) for (let i = 0; i < 20; i++) ctx.getImageData(0, 0, 300, 150);
      canvas.width = canvas.height = 360;
      const before = ctx.fillStyle;
      ctx.fillStyle = "#ffffff";
      ctx.fillRect(0, 0, 360, 360);
      ctx.fillStyle = before;
      draw(ctx);
      answer.canvases[`${name}, ${how}`] = await look(canvas).catch(String);
      canvas.remove();
    }
  }

  // And pdf.js itself, the one the page already has.
  const files = performance.getEntriesByType("resource").map(({ name }) => name).filter((name) => /\/pdf[^/]*\.js$/.test(name) && !name.includes("worker"));
  let pdfjs;
  for (const file of files) {
    const found = await import(file).catch(() => null);
    if (found?.getDocument) pdfjs = found;
  }
  answer.pdfjs = { files, version: pdfjs?.version ?? null };
  if (!pdfjs) return answer;
  for (const [color, text] of [["black", pdfText], ["blue", pdfText.replace("0 0 0 rg", "0 0 1 rg")]]) {
    const doc = await inTime(pdfjs.getDocument({ data: new TextEncoder().encode(text), verbosity: 5 }).promise, 5000);
    const page = await doc.getPage(1);
    const { fnArray, argsArray } = await inTime(page.getOperatorList(), 5000);
    const names = Object.fromEntries(Object.entries(pdfjs.OPS).map(([name, id]) => [id, name]));
    answer[`operators, ${color}`] = fnArray.map((id, i) => `${names[id]} ${JSON.stringify(argsArray[i])}`);
    for (const [how, settings, intent] of [
      ["plain", undefined, "display"],
      ["software", { willReadFrequently: true }, "display"],
      ["without animation frames", undefined, "print"],
      // As the card has it: not on screen until it is drawn.
      ["hidden", undefined, "display"],
      // As the journey did at first: somebody reading it all the while.
      ["read meanwhile", undefined, "display"],
    ]) {
      const [canvas, ctx] = canvasOf({ attached: true, settings });
      if (how === "hidden") canvas.style.display = "none";
      const read = () => ctx.getImageData(0, 0, canvas.width, canvas.height);
      if (how === "read meanwhile") for (let i = 0; i < 20; i++) read();
      const reading = how === "read meanwhile" ? setInterval(read, 2) : 0;
      const viewport = page.getViewport({ scale: 1.8 });
      canvas.width = viewport.width;
      canvas.height = viewport.height;
      const from = performance.now();
      const ended = await inTime(page.render({ canvas, canvasContext: ctx, viewport, intent }).promise, 5000).then(() => "done", String);
      clearInterval(reading);
      canvas.style.display = "";
      answer.renders[`${color}, ${how}`] = { ended, ms: Math.round(performance.now() - from), ...(await look(canvas).catch((error) => ({ error: String(error) }))) };
      canvas.remove();
    }
  }
  // As the card asks for it: by its address, through the network and the worker.
  // Alone, and with two others that are given up on the way, which is what
  // putting the card up three times was.
  for (const [how, others] of [["from its address", 0], ["with two given up", 2]]) {
    const dropped = Array.from({ length: others }, () => pdfjs.getDocument({ url: pdfUrl, verbosity: 5 }));
    for (const one of dropped) {
      one.promise.catch(() => {});
      await wait(30);
      void one.destroy();
    }
    const [canvas, ctx] = canvasOf({ attached: true });
    const ended = await inTime((async () => {
      const page = await (await pdfjs.getDocument({ url: pdfUrl, verbosity: 5 }).promise).getPage(1);
      const viewport = page.getViewport({ scale: 1.8 });
      canvas.width = viewport.width;
      canvas.height = viewport.height;
      await page.render({ canvas, canvasContext: ctx, viewport }).promise;
      return `done, ${(await page.getOperatorList()).fnArray.length} operators`;
    })(), 5000).catch(String);
    answer.renders[how] = { ended, ...(await look(canvas).catch((error) => ({ error: String(error) }))) };
    canvas.remove();
  }
  return answer;
}

export const probePdf = (pdfText, pdfUrl) =>
  `(${inPage})(${JSON.stringify(pdfText)}, ${JSON.stringify(pdfUrl)}).then((answer) => { window.__probe = answer; }, (error) => { window.__probe = { failed: error + " " + error?.stack }; }), true`;
