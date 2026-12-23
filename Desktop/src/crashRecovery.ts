import { invoke } from "@tauri-apps/api/core";

const KEY = "gloom-last-crash-reload";

/** createRoot options: a render error would otherwise leave this window blank until GLOOM restarts. */
export const crashRecovery = {
  onUncaughtError(error: unknown) {
    console.error(error);
    const message = error instanceof Error ? error.stack ?? error.message : String(error);
    invoke("log_ui_error", { message }).catch(() => {});
    // An error that returns right after a reload must not become a reload loop.
    const last = Number(sessionStorage.getItem(KEY) ?? 0);
    if (Date.now() - last < 30_000) return;
    sessionStorage.setItem(KEY, String(Date.now()));
    setTimeout(() => location.reload(), 500);
  },
};
