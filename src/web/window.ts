/** Stands in for `@tauri-apps/api/window`: the browser tab is the window. */
type CloseRequest = { preventDefault(): void };
const current = {
  isFullscreen: () => Promise.resolve(!!document.fullscreenElement),
  setFullscreen: async (on: boolean) => { if (on) await document.documentElement.requestFullscreen(); else if (document.fullscreenElement) await document.exitFullscreen(); },
  /** A browser shows its own question; it can only be asked for before the handler waits for anything. */
  onCloseRequested: (handler: (event: CloseRequest) => void) => {
    const leaving = (event: BeforeUnloadEvent) => handler({ preventDefault: () => event.preventDefault() });
    addEventListener('beforeunload', leaving);
    return Promise.resolve(() => removeEventListener('beforeunload', leaving));
  },
  destroy: () => Promise.resolve(),
};
export const getCurrentWindow = () => current;
