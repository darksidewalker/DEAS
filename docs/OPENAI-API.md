# Official OpenAI provider

Local extension of DEAS 0.4.38, November 10, 2026. This is not an upstream release.

## Configuration

Choose Provider → **OpenAI API (official)**. The endpoint is fixed to `https://api.openai.com/v1`. Add an OpenAI API key under Settings → LLM. The key stays in the existing `deas-llm.json` configuration file; H3 and the managed GGUF worker receive no cloud key.

The transport uses OpenAI Responses rather than Chat Completions, retains image and tool turns, disables response storage, and uses low reasoning where supported. It does not send local temperature, top-p or `chat_template_kwargs`. Failed and incomplete responses remain visible; nothing is replayed automatically.

The **OpenAI compatible** provider and existing local/Ollama behavior stay unchanged.

## Recommended models

These are recommendations, not universal guarantees. Availability and pricing can change; check the provider account before use.

| Model | Role | Settings |
| --- | --- | --- |
| `gpt-6.1-terra` | Recommended for prompts and image analysis. | Low reasoning where supported. |
| `gpt-6.1-sol` | More involved prompts and deeper reasoning. | Low reasoning where supported. |
| `gpt-6-luna` | Simple descriptions with lower intended cost. | Low reasoning where supported. |

The recommended options appear only under **OpenAI API (official)**. The existing **OpenAI compatible** list keeps its models unchanged. An unavailable or failed recommendation stays visible; the user retries explicitly.

## Tests

Run the transport, native H3 bridge and selector unit tests before checking the live account:

```bash
cargo test --manifest-path src-tauri/Cargo.toml --lib openai_api::
cargo test --manifest-path src-tauri/Cargo.toml --lib llm::tests::official_openai
npm test -- --run src/lib/llmRecommendations.test.ts src/features/llm/LlmPanel.test.tsx
```

A live account is still needed to verify model availability, current prices and actual response quality.