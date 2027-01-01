import { invoke } from '@tauri-apps/api/core';
/** Split deployment (PLAN B-17c/d/e): the interface machine's view of a remote compute machine. */
export interface RemoteModel { name: string; category: string }
export interface SplitHandshake { comfy: string; nodes: number; /** Nodes DEAS needs that the machine does not have. */ missing: string[] }
/** B-17c: model names the compute machine exposes from its object_info loader nodes. */
export const remoteModels = (baseUrl: string, token?: string | null) =>
  invoke<RemoteModel[]>('native_remote_models', { baseUrl, token: token ?? null });
/** B-17d: fetch a finished job's outputs into the interface machine's library. */
export const fetchOutputs = (baseUrl: string, token: string | null, promptId: string, dest: string) =>
  invoke<string[]>('native_fetch_outputs', { baseUrl, token, promptId, dest });
/** TCP to open on the compute machine, UDP on the machine that searches; DEAS cannot open them itself. */
export const firewallHint = () =>
  invoke<{ tcp: number; udp: number }>('native_firewall_hint');
/** B-17b: wait for a compute machine to announce itself; null when none does. It never tells its pairing code. */
export const discoverCompute = (timeoutMs?: number) =>
  invoke<{ url: string } | null>('native_discover_compute', { timeoutMs: timeoutMs ?? 6000 });
/** B-17e: is the machine there, and has it what DEAS needs? Rejects when it does not answer. */
export const splitHandshake = (baseUrl: string, token?: string | null) =>
  invoke<SplitHandshake>('native_split_handshake', { baseUrl, token: token ?? null });