import { useEffect, useState } from "react";
import { api, on, type CompressProgress } from "../api";
import { reportError, toast } from "../lib/toast";

/** Shown before compressing clips imported from SteelSeries Moments. */
export const MOMENTS_WARNING =
  "Compression re-encodes clips to AV1 and replaces the files in place. SteelSeries Moments may no longer play or recognize the imported Moments clips afterwards. This can't be undone.";

const IDLE: CompressProgress = { done: 0, total: 0, current: null };

/** Live progress of the compression batch (`total` 0: idle). */
export function useCompressProgress(): CompressProgress {
  const [p, setP] = useState<CompressProgress>(IDLE);
  useEffect(() => {
    let live = true;
    api.compressProgress().then(
      (v) => live && setP(v),
      () => {},
    );
    // A fresh callback per subscription: StrictMode subscribes twice, and a shared one would be unsubscribed by the first cleanup.
    const off = on("compress-progress", (v) => setP(v));
    return () => {
      live = false;
      off();
    };
  }, []);
  return p;
}

export async function cancelCompression() {
  try {
    const n = await api.compressCancel();
    if (n > 0) toast.info(`Stopped: ${n} waiting ${n === 1 ? "clip" : "clips"} left uncompressed. The current clip finishes.`);
  } catch (e) {
    reportError("Could not stop compression", e);
  }
}

/** Bar + "n of N" + Cancel. Renders nothing while idle. */
export function CompressProgressBar({ compact = false }: { compact?: boolean }) {
  const p = useCompressProgress();
  if (p.total === 0) return null;
  // The running clip counts as half done so the bar moves during long encodes.
  const pct = Math.min(100, ((p.done + (p.current ? 0.5 : 0)) / p.total) * 100);
  const label = `Compressing ${Math.min(p.done + 1, p.total)} of ${p.total}`;
  return (
    <div className={`compress-progress${compact ? " compact" : ""}`} role="status" title={p.current ? label : `${label} (waiting for a game to end or the queue to start)`}>
      <span className="compress-progress-label">{label}</span>
      <progress max={100} value={pct} aria-label={label} />
      <button type="button" className="btn btn-small" onClick={() => void cancelCompression()}>
        Cancel
      </button>
    </div>
  );
}
