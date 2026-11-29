import type { Cs2GsiInfo } from "../api";

/** Texts of the Counter-Strike 2 Settings section. */

export function cs2StatusText(info: Cs2GsiInfo | null): string {
  if (!info) return "Checking…";
  switch (info.status) {
    case "installed":
      return "Installed";
    case "stale":
      return "Needs update";
    case "not_installed":
      return "Not installed";
    case "not_found":
      return "Counter-Strike 2 not found";
  }
}

export function cs2ListenerText(info: Cs2GsiInfo | null): string {
  if (!info) return "–";
  if (info.listener_error) return `${info.listener_error}. Close that program; ClipVault keeps trying.`;
  return info.receiving ? "Receiving data from CS2" : "Waiting for CS2";
}

/** The install button's label, or null when there is nothing to install. */
export function cs2InstallLabel(info: Cs2GsiInfo | null): string | null {
  if (info?.status === "not_installed") return "Install integration";
  if (info?.status === "stale") return "Update integration";
  return null;
}
