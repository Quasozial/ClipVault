/**
 * Keeping the clip page's separate audio tracks with the video, without the DOM.
 *
 * Every audio track plays from its own element (a <video> only plays the
 * first track); the video itself is muted while they work.
 */

/** Re-sync a track on play/pause/seek when it is further than this from the video (s). */
export const SYNC_TOLERANCE = 0.02;
/** While playing, re-sync a track when it drifts further than this from the video (s). */
export const MAX_DRIFT = 0.12;

/** Whether the separate tracks play (and the video is muted). */
export function playsSeparately(trackCount: number | undefined, audioFailed: boolean): boolean {
  return Boolean(trackCount && trackCount > 0 && !audioFailed);
}

/** Where to seek a track at `audioT` to follow the video at `videoT`, or `null` to leave it. */
export function resyncTarget(audioT: number, videoT: number, tolerance: number): number | null {
  return Math.abs(audioT - videoT) > tolerance ? videoT : null;
}
