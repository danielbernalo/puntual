import { isEnabled } from "@tauri-apps/plugin-autostart";
import { isPermissionGranted, requestPermission } from "@tauri-apps/plugin-notification";
import type { Capability, NotificationState } from "./checklist";

/** The autostart plugin is registered only in release builds: failures mean "unavailable". */
export async function readAutostart(): Promise<Capability> {
  try {
    return (await isEnabled()) ? "on" : "off";
  } catch {
    return "unavailable";
  }
}

export async function readNotifications(): Promise<NotificationState> {
  try {
    return (await isPermissionGranted()) ? "granted" : "denied";
  } catch {
    return "unavailable";
  }
}

export async function askNotifications(): Promise<NotificationState> {
  try {
    return (await requestPermission()) === "granted" ? "granted" : "denied";
  } catch {
    return "unavailable";
  }
}
