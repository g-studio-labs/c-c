// First: it drops what a different person left stored, before any store reads it.
import "./lib/core/seat";
import "./lib/zod-config";
import { registerServiceWorker } from "./lib/push";
import { isTauri, isWebBuild } from "./lib/platform";
import { startCore } from "./lib/core-session";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";
import { useThemeStore, watchSystemTheme } from "./store/theme.store";
import { useLocaleStore } from "./store/locale.store";
import { initI18n } from "./lib/i18n";
import { installOrgSwitch } from "./store/org-switch";
import { installPlaces } from "./store/places";
import { guardWindowAgainstFileDrops } from "./lib/dropped";
import { installPasteGuard } from "./lib/paste-guard";
import { toast } from "sonner";
import i18next from "i18next";
import { closeOrphanTerminals } from "./store/terminal.store";
import { installPauseWhenHidden } from "./lib/pause-hidden";

// Apply the theme before the first paint — doing it inside a component would
// flash the light palette for a frame on every launch.
useThemeStore.getState().apply();
watchSystemTheme();

// El idioma, por lo mismo: montar en inglés para saltar al castellano un
// instante después se ve como un parpadeo, y encima con el texto moviéndose.
// `initI18n` lee la preferencia ya rehidratada; `apply` la vuelve a resolver por
// si el arranque fue antes de que el almacenamiento contestara.
initI18n(useLocaleStore.getState().resolved);
useLocaleStore.getState().apply();

// Antes de montar nada: el primer cambio de org puede ser el de `fetchOrgs`
// al arrancar, si la org guardada ya no es tuya.
installOrgSwitch();
installPlaces();
// Un fichero soltado fuera de una zona no abre la ventana en él.
guardWindowAgainstFileDrops();
// Y una imagen pegada en un campo de texto no se intenta meter (ver
// `paste-guard`): se dice que ahí sólo cabe texto.
installPasteGuard(() => toast.info(i18next.t("common:misc.textOnlyHere")));
void closeOrphanTerminals();
// Con la ventana oculta, las animaciones en pausa.
installPauseWhenHidden();
// La versión web registra su service worker: es lo que recibe la campana con
// la app cerrada (W2). En el escritorio no hay.
if (isWebBuild) void registerServiceWorker();

// La sesión la tiene el core, y hay que preguntársela antes de pintar: si no,
// el primer render no sabe si hay alguien dentro y enseña el login un instante.
// En el escritorio es una llamada local, sin red. En la web hay que bajarlo, y
// quien espera es `CoreGate`: las páginas públicas se pintan sin él.
const ready = isTauri ? startCore().catch(() => {}) : Promise.resolve();

void ready.then(() => {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
});
