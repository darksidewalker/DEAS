import { invoke } from '@tauri-apps/api/core';

export type LlmProvider = 'local' | 'ollama' | 'openai' | 'openaiapi';
export interface LlmConfig { provider: LlmProvider; baseUrl: string; apiKey?: string }
export interface LlmModelRef { id: string; provider: LlmProvider }
export interface LlmModel extends LlmModelRef { name: string }
export type LlmSkipReason = 'projector' | 'notLanguage' | 'format' | 'unreadable' | 'link' | 'folderName' | 'name';
/** A file in the llm folder that is not offered, and why; `detail` is the GGUF type of a model that is no language model. */
export interface LlmSkipped { file: string; reason: LlmSkipReason; detail: string }
export interface LlmModels { models: LlmModel[]; warnings: string[]; folder?: string; skipped?: LlmSkipped[] }
/** `contextTokens`: the window the request needs (4096, 8192, 16384 or 32768); absent = 4096. `json`: the answer must be one JSON object (Ollama and the local runner constrain decoding). */
export interface LlmRequest { model: LlmModelRef; system: string; prompt: string; maxTokens: number; temperature: number; contextTokens?: number; json?: boolean }
export interface LlmResult { text: string; backend: LlmProvider }
export const defaultLlmConfig: LlmConfig = { provider: 'local', baseUrl: 'http://127.0.0.1:11434' };

/** Host of an LLM server that is not this machine, else ''. Pictures sent to it leave this computer. */
export function remoteLlmHost(baseUrl: string): string {
  try {
    const host = new URL(baseUrl).hostname;
    return /^(localhost|127(\.\d+){3}|\[::1\])$/.test(host) ? '' : host;
  } catch { return ''; }
}

export const llmSetupEvent = 'deas:llm-setup-required';
export function requestLlmSetup(): void {
  window.dispatchEvent(new Event(llmSetupEvent));
}

/** Configuration only: never probe a configured remote service or start/load a model. */
export async function hasLlmConfiguration(root?: string): Promise<boolean> {
  if (!root) return false;
  const config = await invoke<LlmConfig>('native_llm_read', { root });
  if (config.provider !== 'local') return !!config.baseUrl.trim();
  const local = await discoverLlmModels(root);
  // An unreadable model folder is a diagnostic failure, not proof of missing configuration.
  if (!local.models.length && local.warnings.length) throw new Error(local.warnings.join('\n'));
  return local.models.length > 0;
}

/** Read-only discovery of local models and the saved optional external endpoint. */
export function discoverLlmModels(root: string): Promise<LlmModels> {
  return invoke<LlmModels>('native_llm_models', { root });
}

/** Explicit completion with a per-request model, never a global model preference. */
export function generateLlm(root: string, request: LlmRequest, requestId?: string): Promise<LlmResult> {
  return invoke<LlmResult>('native_llm_generate', { root, request, ...(requestId ? { requestId } : {}) });
}
/** Ends the generation started with this id: the server connection is closed, a local model is unloaded. */
export const cancelLlm = (requestId: string): Promise<boolean> => invoke<boolean>('native_llm_cancel', { requestId });
/** What a generation ended by `cancelLlm` answers. */
export const llmCancelled = (e: unknown): boolean => (e instanceof Error ? e.message : String(e)) === 'LLM generation cancelled';
