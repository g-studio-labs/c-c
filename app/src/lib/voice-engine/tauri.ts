import { invoke } from "@tauri-apps/api/core";

import type { DeviceList, MicReading, VoiceEngine } from "./types";

/** El motor de escritorio: LiveKit en Rust, dentro del proceso de Tauri. */
export const tauriEngine: VoiceEngine = {
  canShareScreen: () => true,
  listDevices: () => invoke<DeviceList>("voice_list_devices"),
  setDevice: (kind, deviceId) => invoke("voice_set_device", { kind, deviceId }),
  micLevel: () => invoke<MicReading>("voice_mic_level"),
};
