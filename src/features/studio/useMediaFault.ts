import { useEffect, useRef, useState, type SyntheticEvent } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';

/** What a player tried to load; the address itself never reaches the Logs. */
export function mediaSourceKind(src: string): 'empty' | 'blob' | 'asset' | 'backend' {
  if (!src) return 'empty';
  if (src.startsWith('blob:')) return 'blob';
  return /^(asset:|https?:\/\/asset\.localhost)/i.test(src) ? 'asset' : 'backend';
}

/**
 * The failure of a preview player, shown in its caption because the native webview shows none. It belongs to the player that failed:
 * when that one loads after all, or the preview shows something else (`shown`), the text goes. A user saw *error 4* under a video
 * that was playing, left over from an earlier load.
 */
export function useMediaFault(...shown: unknown[]) {
  const [text, setText] = useState('');
  const failed = useRef<EventTarget | null>(null);
  const clear = () => { failed.current = null; setText(''); };
  useEffect(clear, shown); // eslint-disable-line react-hooks/exhaustive-deps
  return {
    text,
    onError: (e: SyntheticEvent<HTMLMediaElement>) => {
      const player = e.currentTarget, m = player.error;
      if (!m) return;
      failed.current = player;
      setText(`error ${m.code}${m.message ? `: ${m.message}` : ''}`);
      if (isTauri()) void Promise.resolve(invoke('native_logs_media_playback_error', { code: m.code, source: mediaSourceKind(player.currentSrc || player.src) })).catch(() => undefined);
    },
    /** For an ancestor of the players: media events do not bubble, but they pass its capture phase. */
    onLoadedDataCapture: (e: SyntheticEvent) => { if (e.target === failed.current) clear(); },
  };
}
