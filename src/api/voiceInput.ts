import { invoke } from "@tauri-apps/api/core";

/** Shrink the main window into the top-centred voice capsule and focus it. */
export function enterVoiceBar(glassLevel: string, dark: boolean): Promise<void> {
  return invoke("enter_voice_bar", { glassLevel, dark });
}

/** Resize the capsule height as its live content grows; stays top-centred. */
export function resizeVoiceBar(height: number): Promise<void> {
  return invoke("resize_voice_bar", { height });
}

/** Restore full window geometry, shadow and native backdrop; returns vibrancy kind. */
export function exitVoiceBar(): Promise<string | null> {
  return invoke("exit_voice_bar");
}

/** Toggle Windows Win+H on; macOS sends AppKit `startDictation:`. */
export function startSystemDictation(): Promise<void> {
  return invoke("start_system_dictation");
}

/** Stop the OS dictation session that this window started. */
export function stopSystemDictation(): Promise<void> {
  return invoke("stop_system_dictation");
}
