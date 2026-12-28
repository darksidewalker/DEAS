/** Stands in for `@tauri-apps/api/event`. */
import { on } from './transport';
export const listen = <T>(event: string, handler: (event: { event: string; id: number; payload: T }) => void) =>
  Promise.resolve(on(event, payload => handler({ event, id: 0, payload: payload as T })));
