import { Component, type ErrorInfo, type ReactNode } from "react";
import type { Route } from "../lib/stores";

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Full-page error with the reason and ways out (render crash, failed start). */
export function ErrorScreen(props: { title: string; error: unknown; showBack?: boolean }) {
  return (
    <div className="empty" role="alert">
      <p>{props.title}</p>
      <p className="muted">{message(props.error)}</p>
      <div className="empty-actions">
        <button type="button" className="btn btn-primary" onClick={() => window.location.reload()}>
          Reload
        </button>
        {props.showBack && (
          <button type="button" className="btn" onClick={() => (window.location.hash = "#/")}>
            Back to library
          </button>
        )}
      </div>
    </div>
  );
}

/** Key of the boundary around a page: a new page (or clip) starts without the error. */
export function pageKey(route: Route): string {
  return route.page === "clip" ? `clip:${route.id}` : route.page;
}

type State = { error: unknown; failed: boolean };

/**
 * Catches a render error in a page so the tray app does not go blank until
 * restarted. Keyed by [`pageKey`] in App: navigating elsewhere resets it.
 */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { error: null, failed: false };

  static getDerivedStateFromError(error: unknown): State {
    return { error, failed: true };
  }

  componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error("render error", error, info.componentStack);
  }

  render() {
    if (this.state.failed) {
      return <ErrorScreen title="Something went wrong on this page." error={this.state.error} showBack />;
    }
    return this.props.children;
  }
}
