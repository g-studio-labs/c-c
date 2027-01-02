/**
 * Lo que la pantalla le pide al motor de la llamada **directamente**: elegir
 * aparato y el medidor. Entrar, salir, silenciarse y lo demás lo manda el core
 * (`core/src/voice.rs`), que es quien lleva la llamada.
 *
 * Hay dos motores: en el escritorio el de Rust, porque el webview de Linux no
 * tiene WebRTC (`docs/voz.md` §1-2); en la web, `livekit-client`.
 */

export interface Device {
  id: string;
  name: string;
  current: boolean;
}

export interface DeviceList {
  mics: Device[];
  cams: Device[];
}

/** El formato con el que se abrió de verdad el micrófono. */
export interface MicFormat {
  dispositivo: string;
  ritmo: number;
  canales: number;
  formato: string;
  ritmoDeLaFuente: number;
  coincide: boolean;
}

/** Una lectura del medidor del micrófono. */
export interface MicReading {
  enLlamada: boolean;
  picoMilesimas: number;
  formatoEntrada: MicFormat | null;
  error: string | null;
}

export interface VoiceEngine {
  /** Si este motor puede compartir pantalla aquí. Un móvil no puede. */
  canShareScreen(): boolean;
  listDevices(): Promise<DeviceList>;
  setDevice(kind: "mic" | "cam", deviceId: string): Promise<void>;
  micLevel(): Promise<MicReading>;
}
