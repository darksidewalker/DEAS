import { invoke } from '@tauri-apps/api/core';
/** Split deployment (PLAN B-17c/d/e): the interface machine's view of a remote compute machine. */
export interface RemoteModel { name: string; category: string }
export interface SplitHandshake { localApp: string; remoteComfy: string | null; remoteNodes: number | null; drift: string[] }
/** B-17c: model names the compute machine exposes from its object_info loader nodes. */
export const remoteModels = (baseUrl: string, token?: string | null) =>
  invoke<RemoteModel[]>('native_remote_models', { baseUrl, token: token ?? null });
/** B-17d: fetch a finished job's outputs into the interface machine's library. */
export const fetchOutputs = (baseUrl: string, token: string | null, promptId: string, dest: string) =>
  invoke<string[]>('native_fetch_outputs', { baseUrl, token, promptId, dest });
/** The firewall ports the compute machine must open; DEAS cannot open them itself. */
export const firewallHint = () =>
  invoke<{ tcp: number; udp: number; note: string }>('native_firewall_hint');
/** B-17b onboarding: wait for a compute-machine LAN announcement; null when none answers. */
export const discoverCompute = (timeoutMs?: number) =>
  invoke<{ deas: boolean; url: string; token: string; port: number } | null>('native_discover_compute', { timeoutMs: timeoutMs ?? 6000 });
/** B-17e: connect-time handshake; names the gap between the two machines. */
export const splitHandshake = (baseUrl: string, token?: string | null) =>
  invoke<SplitHandshake>('native_split_handshake', { baseUrl, token: token ?? null });