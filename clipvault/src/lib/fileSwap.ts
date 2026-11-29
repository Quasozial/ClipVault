import type { CompressStage } from "../api";

/**
 * When the clip page's player must let go of its file or load it again while
 * background compression replaces it, without React or the DOM. One tracker
 * per opened clip.
 *
 * The compressed file cannot replace one the player holds open: at
 * `swapping` the video releases it, and once the stage ends a fresh element
 * loads it again. The swap can also succeed while the player still has the
 * file open (no `swapping` seen): a `clip-updated` with a new size then means
 * the file was replaced under it, and it must reload too.
 */
export class FileSwapTracker {
  /** Size of the file the player has loaded; `null` until the clip loaded. */
  private loadedSize: number | null = null;
  /** The player let go of the file for a swap and has not reloaded yet. */
  private released = false;
  /** A `compress-status` event arrived: newer than any status asked for before. */
  private heard = false;

  /** The clip loaded with this file size. */
  loaded(size: number) {
    this.loadedSize = size;
  }

  /** A `clip-updated` for this clip: `true` when the player must reload. */
  clipUpdated(size: number): boolean {
    const before = this.loadedSize;
    this.loadedSize = size;
    return before !== null && before !== size && !this.released;
  }

  /**
   * A `compress-status` event for this clip. `hasVideo`: a player element
   * exists to release. Returns what the player must do.
   */
  stage(stage: CompressStage | null, hasVideo: boolean): "release" | "reload" | null {
    this.heard = true;
    if (stage === "swapping" && !this.released && hasVideo) {
      this.released = true;
      return "release";
    }
    if (stage === null && this.released) {
      this.released = false;
      return "reload";
    }
    return null;
  }

  /** Whether the answer to the initial status request may still be applied. */
  initialStatusApplies(): boolean {
    return !this.heard;
  }
}
