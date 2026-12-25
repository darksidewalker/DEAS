/** Time a job has been waiting or running, as this window saw it: a job found running after a restart counts from then. */
export interface StateSpan { state: string; since: number }
export const observeState = (prev: StateSpan | undefined, state: string, now: number): StateSpan => prev?.state === state ? prev : { state, since: now };
/** `0:07`, `12:30`, `1:02:03`. */
export function clock(ms: number): string {
 const s = Math.max(0, Math.floor(ms / 1000)), h = Math.floor(s / 3600), two = (n: number) => String(n).padStart(2, '0');
 return h ? `${h}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
}
