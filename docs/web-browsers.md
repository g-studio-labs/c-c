# En qué navegadores corre la web

La web lleva el core en WebAssembly (`wasm/`). Esto dice desde qué versión
funciona, qué pasa por debajo y cómo se comprueba. Consultado el 2 de enero de
2027 (command-and-control-714).

## El mínimo

| | Todo | Sólo las páginas públicas¹ |
|---|---|---|
| Safari en Mac, iPhone y iPad | **17.4** (5-mar-2024) | 16.4 |
| Chrome y Edge | **119** (31-oct-2023) | 111 |
| Firefox | **128** (9-jul-2024) | 128 |

¹ Un documento compartido, las ligas del correo y las descargas. No usan el
core. **Entrar a una llamada con invitación sí**: la página es pública, pero la
llamada va por el core y pide la columna «Todo».

En iPhone el motor es el del sistema: hace falta **iOS 17.4**, que tienen del
[iPhone XR, XS y SE de 2.ª generación en adelante](https://support.apple.com/guide/iphone/iphone-models-compatible-with-ios-17-iphe3fa5df43/17.0/ios/17.0).
En uno anterior, como mucho, las páginas públicas.

**Por debajo nunca hay una pantalla en blanco:**

- Si ni siquiera puede pintar, `app/web/browser-check.js` lo dice. Va aparte y
  antes que la app, porque un Safari anterior a 16.4 no llega a leerla.
- Si pinta pero no puede con el core, lo dice `CoreGate` y **no lo arranca**.
  También si WebAssembly está apagado. Y si sólo falló la descarga, «Reintentar».
- A un invitado se lo dice `JoinCall` al abrir el enlace, antes de pedir entrar.

## De dónde sale cada número

Los tres que mandan:

- **Safari 17.4, por un fallo del motor.** Sobre el papel bastaba 16.4. Pero el
  compilador rápido de JavaScriptCore (BBQ) corrompe la memoria de WebAssembly:
  [WebKit 263913](https://bugs.webkit.org/show_bug.cgi?id=263913), visto en
  Safari 17 e iOS 17.1, arreglado el
  [19-dic-2023](https://github.com/WebKit/WebKit/pull/22029). Aquí el core se
  rompió en WebKit 16.4 y 17.0 («Out of bounds memory access»), y con ese
  compilador apagado 16.4 pasó entero. WebKit 17.4 pasa, tres de tres. Se
  reconoce por `Promise.withResolvers`, que llegó en
  [esa versión](https://developer.apple.com/documentation/safari-release-notes/safari-17_4-release-notes)
  y es lo que deja a Chrome en 119.
- **Firefox 128 y Chrome 111, por los estilos.**
  [Tailwind 4](https://tailwindcss.com/docs/compatibility) pide Chrome 111,
  Safari 16.4 y Firefox 128.
- **Safari 16.4, para pintar algo.** El JavaScript lleva expresiones con
  [`(?<=…)`](https://developer.mozilla.org/docs/Web/JavaScript/Reference/Regular_expressions/Lookbehind_assertion);
  uno anterior rechaza el fichero entero.

Lo demás que usa de verdad. Versiones de
[webassembly.org/features](https://webassembly.org/features/) (21-dic-2026) y de
[browser-compat-data 8.1.14](https://github.com/mdn/browser-compat-data/releases/tag/v8.1.14)
(17-dic-2026), que es lo que enseña MDN:

| Qué | Para qué | Chrome | Firefox | Safari | iOS |
|---|---|---|---|---|---|
| WASM: reference types | `wasm-bindgen` | 96 | 79 | 15.1 | 15.1 |
| WASM: bulk memory, float-to-int | el core | 75 | 79 | 15.1 | 15.1 |
| WASM: multi-value | el core | 86 | 78 | 13.1 | 13.4 |
| WASM: sign extension | el core | 74 | 62 | 14.1 | 14.5 |
| [`instantiateStreaming`](https://developer.mozilla.org/docs/WebAssembly/Reference/JavaScript_interface/instantiateStreaming_static) | arrancarlo mientras baja | 60 | 58 | 15 | 15 |
| [`'wasm-unsafe-eval'`](https://developer.mozilla.org/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/script-src) en la CSP | dejarlo compilar | 97 | 102 | 16 | 16 |
| [`fetch` por trozos](https://developer.mozilla.org/docs/Web/API/Response/body) | el canal en vivo (no es `EventSource`) | 43 | 65 | 10.1 | 10.3 |
| [Web Locks](https://developer.mozilla.org/docs/Web/API/LockManager) | renovar la sesión de una pestaña en una | 69 | 96 | 15.4 | 15.4 |
| [evento `storage`](https://developer.mozilla.org/docs/Web/API/Window/storage_event) | salir en todas las pestañas | 1 | 45 | 4 | 4 |
| [`import()`](https://developer.mozilla.org/docs/Web/JavaScript/Reference/Operators/import) | bajar el core y lo pesado aparte | 63 | 67 | 11.1 | 11.3 |
| [`crypto.randomUUID`](https://developer.mozilla.org/docs/Web/API/Crypto/randomUUID) | ids | 92 | 95 | 15.4 | 15.4 |
| [`AudioContext`](https://developer.mozilla.org/docs/Web/API/AudioContext) | sonidos de aviso | 35 | 25 | 14.1 | 14.5 |

No usa SIMD, hilos ni memoria de 64 bits de WebAssembly, ni IndexedDB,
`BroadcastChannel` ni `EventSource`. Los ficheros van por `<input>`, arrastrar y
pegar, que tienen todos; no usa la API de acceso a ficheros, que Safari y
Firefox no tienen entera. La [tabla de estado de
WebKit](https://webkit.org/status/) está retirada y manda a MDN: por eso lo de
Safari sale de MDN y de sus notas.

**Con el mínimo cumplido, esto todavía pide más:**

- **Ver un PDF:** pdf.js da por buenos
  [Safari 18 y Chrome 125](https://github.com/mozilla/pdf.js/blob/v6.2.108/gulpfile.mjs)
  en su versión `legacy`, que es la que se usa. En WebKit 17.4 y Chrome 112 se
  dibujó el de prueba.
- **Avisos con la app cerrada:** [Safari 16 en Mac](https://developer.mozilla.org/docs/Web/API/PushManager);
  en iPhone, 16.4 y con la web añadida a la pantalla de inicio
  ([WebKit](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/)).
- **Compartir pantalla desde un iPhone:** [iOS 27](https://developer.mozilla.org/docs/Web/API/MediaDevices/getDisplayMedia).

## Cómo se comprueba

`app/browsers/journey.mjs` recorre la web compilada: el core no baja y se
reintenta, entrar, recargar, Mi trabajo, un mensaje en vivo, el token caduca, un
PDF, salir (también en la otra pestaña, sin que quede nada guardado) y entrar
otra persona. Falla si la página dio un error o la CSP bloqueó algo.
`server.mjs` la sirve con las cabeceras de `app/web/*.conf` y un backend de
mentira; `parity.sh` comprueba que contesta lo mismo que el nginx de producción.

```sh
wasm/build.sh --box                                       # el core, en la caja
cd app && bun run build:web && browsers/compress.sh
browsers/parity.sh
browsers/run-local.sh 1.66.1 firefox webkit               # los de hoy
browsers/run-local.sh 1.40.1 webkit                       # 17.4
browsers/run-local.sh 1.32.3 webkit -- --expect public-only   # 16.4
browsers/run-local.sh 1.25.2 webkit -- --expect nothing       # 16.0
```

**El WebKit de Playwright no es Safari**: es el mismo motor compilado para Linux,
sin lo que pone Apple, y en otro procesador. Avisa pronto; no es la prueba final.

**Safari de verdad** corre en una Mac de GitHub con `web-browsers.yml`, sólo a
mano o al subir una rama `safari-run/<algo>`. La Mac no compila nada. Trae
[Safari 27.2](https://github.com/actions/runner-images/blob/main/images/macos/macos-15-arm64-Readme.md)
y es `macos-15` y no `macos-latest`, porque en ésa Safari
[no dibuja la página](https://github.com/actions/runner-images/issues/15474) y
las capturas salen en blanco. Sólo prueba esa versión: 17.4 de verdad no se ha
probado.

**Hasta hoy, ninguna corrida en Safari ha salido en verde.** Hay dos, del
2-ene-2027, las dos en rojo:

- La [primera](https://github.com/g-studio-labs/c-c/actions/runs/53273618987)
  pasó seis pasos y falló en el PDF; los de después no se corrieron.
- La [segunda](https://github.com/g-studio-labs/c-c/actions/runs/53275405037)
  pasó también salir y la otra pestaña. Falló al leer los píxeles del PDF, al
  entrar la segunda persona (faltó una letra de su nombre) y en el último paso,
  por los errores que dejaba la sonda del PDF.

Lo que se cambió por ellas, y todo lo posterior, no se ha corrido allí.

**Lo que la prueba no puede comprobar, lo dice** (una nota en el registro y en
`<navegador>-state.json`) y no lo da por bueno:

- **Los píxeles de un PDF en esa Mac.** Ahí Safari no deja leer ningún canvas, ni
  uno suelto sin nada nuestro (`InvalidStateError`, 2-ene-2027). Se comprueba que
  pdf.js termina y que pide el cuadro negro sobre papel blanco. Donde un canvas
  suelto sí se lee, los píxeles se exigen. Si es cosa de la máquina o de Safari
  27.2 no se sabe: hace falta abrir un PDF en una Mac de verdad.
- **Las teclas que pierde el robot.** El campo tiene que llevar lo que llegó a la
  página: si no, la letra la perdió la web y la prueba falla. Lo que no llegó lo
  perdió el robot: lo dice y escribe otra vez, una sola.

**iPhone:** nada de esto lo abre. Comparte motor con Safari, pero no se ven el
teclado, el tamaño, la suspensión en segundo plano ni la web instalada. Haría
falta arrancar el simulador de iOS de la misma máquina y manejarlo con
`safaridriver` (`platformName: iOS`), unos minutos más de Mac por corrida.
