/** Where copying an export to the clipboard stands. */
export type CopyState = "copying" | "copied" | { error: string };

export function shareStatusText(s: CopyState): string {
  if (s === "copying") return "Copying…";
  if (s === "copied") return "Copied – paste it in Discord with Ctrl+V";
  return `Exported, but could not copy: ${s.error}`;
}
