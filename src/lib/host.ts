import { text as hostText } from '../web/texts';

/** Where the interface runs. `vite build --mode server` makes it a page of `deas-server` (PLAN B-01). */
declare const __WEB_HOST__: boolean | undefined;
export const webHost: boolean = typeof __WEB_HOST__ !== 'undefined' && __WEB_HOST__;

/** A result ComfyUI still holds. A browser cannot reach ComfyUI; the server passes on this much. */
export const backendView = (base: string, query: URLSearchParams): string => webHost ? `/api/backend/view?${query}` : `${base}view?${query}`;
export const joinCheckUrl = (endpoint: string): string => webHost ? '/api/backend/join-check' : `${endpoint}/df_h3_continuity/assembly/preflight`;

/** Show a file in the file manager; a browser downloads it instead (`src/web/core.ts`), so the button says so. */
export const revealLabel = (label: string): string => webHost ? hostText('toDevice') : label;
