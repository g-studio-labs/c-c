// Runs before anything else in the web app, as a plain script: a browser that
// is too old cannot even parse the app, and would show a blank page. So this
// one is written for browsers of ten years ago, and is not transpiled.
//
// What it asks for is what it takes to paint any page: Safari 16.4, Chrome and
// Edge 111, Firefox 128. The core asks for more, and is told of in `CoreGate`:
// the public pages do without it, and someone who was sent a link may well
// have an old phone. The words name the versions that run everything
// (`docs/web-browsers.md`).
//
// Its words are `start.old*` of the catalogs: `browser-check.plugin.ts`.
(function () {
  var texts = __TEXTS__;

  function lacksSomething() {
    try {
      // Safari 16.4. The app and its libraries have such expressions written
      // down, and with one that is not understood nothing of the file runs.
      new RegExp("(?<=a)b");
      // Chrome 111 and Firefox 113; Firefox 128. The styles are made with these.
      return !(CSS.supports("color", "color-mix(in oklab, red, blue)") && window.CSSPropertyRule);
    } catch (error) {
      return true;
    }
  }

  if (!lacksSomething()) return;

  var language = /^es/i.test(navigator.language || "") ? "es" : "en";
  var text = texts[language];
  // Over everything, and not inside `#root`: if the app does manage to start,
  // it does not take it away.
  var notice = document.createElement("div");
  notice.id = "unsupported-browser";
  notice.setAttribute("role", "alert");
  notice.setAttribute("lang", language);
  notice.style.cssText =
    "position:fixed;top:0;right:0;bottom:0;left:0;z-index:2147483647;overflow:auto;padding:20vh 24px 24px;" +
    "background:#0b0b0f;color:#f4f4f5;text-align:center;font:16px/1.5 -apple-system,'Segoe UI',Roboto,sans-serif";
  function line(tag, words, style) {
    var one = document.createElement(tag);
    one.appendChild(document.createTextNode(words));
    one.style.cssText = "margin:0 auto 12px;max-width:30em;" + style;
    notice.appendChild(one);
  }
  line("h1", text.title, "font-size:20px;font-weight:600");
  line("p", text.body, "");
  line("p", text.phone, "color:#a1a1aa");
  document.body.appendChild(notice);
})();
