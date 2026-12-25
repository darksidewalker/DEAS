"""The sung words of one song with their times, as JSON, by a local Whisper model; runs and exits.

Run by DEAS (src-tauri/src/movie_song.rs) with the managed environment's own Python, on the CPU and
offline: `transformers` is there already, the model folder is the user's. The song arrives decoded
(mono, 16 kHz, 32-bit float). Standard output holds one JSON object, {"words": [[start, end, text], ...]}
or {"error": code}; nothing else is printed, because the caller treats other output as a failure.
"""
import json
import os
import sys

RATE = 16000


def words_of(chunks, seconds):
    """Whisper's word chunks as [start, end, text], in order and inside the song. A word that seems to
    last over two seconds followed a pause: only its end is right, so it is taken to start a second
    before it."""
    out = []
    for chunk in chunks:
        text = " ".join(str(chunk.get("text") or "").split())
        start, end = (chunk.get("timestamp") or (None, None))[:2]
        if not text or start is None:
            continue
        start = min(max(0.0, float(start)), seconds)
        end = min(seconds, max(start, float(end) if end is not None else start + 0.4))
        if end - start > 2.0:
            start = end - 1.0
        out.append([round(start, 2), round(end, 2), text])
    return sorted(out, key=lambda w: w[0])


def physical_cores():
    try:
        import psutil
        return psutil.cpu_count(logical=False) or 1
    except Exception:
        return max(1, (os.cpu_count() or 2) // 2)


def main(folder, song, language):
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", TOKENIZERS_PARALLELISM="false",
                      TRANSFORMERS_VERBOSITY="critical", CUDA_VISIBLE_DEVICES="")
    import warnings
    warnings.filterwarnings("ignore")
    import numpy as np
    import torch
    from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor, pipeline
    # Twice as many threads as cores make this slower, not faster.
    torch.set_num_threads(physical_cores())
    # 109 s of song on 8 cores: 22 s with bfloat16 where the processor has it, else 54 s, same words.
    try:
        kind = torch.bfloat16 if torch.cpu._is_avx512_bf16_supported() else torch.float32
    except AttributeError:
        kind = torch.float32
    audio = np.fromfile(song, dtype=np.float32)
    # Only the folder itself, only safetensors, no code from it.
    options = {"local_files_only": True, "trust_remote_code": False}
    model = AutoModelForSpeechSeq2Seq.from_pretrained(folder, dtype=kind, use_safetensors=True, **options)
    processor = AutoProcessor.from_pretrained(folder, **options)
    listen = pipeline("automatic-speech-recognition", model=model, tokenizer=processor.tokenizer,
                      feature_extractor=processor.feature_extractor, device="cpu", dtype=kind)
    # Without `chunk_length_s` the song is read in one go: overlapping pieces sang words twice.
    settings = {"task": "transcribe", **({"language": language} if language else {})}
    result = listen({"raw": audio, "sampling_rate": RATE}, return_timestamps="word", generate_kwargs=settings)
    return {"words": words_of(result.get("chunks") or [], len(audio) / RATE)}


if __name__ == "__main__":
    # Libraries may write to either stream: only the answer goes to the real standard output.
    answer = os.fdopen(os.dup(1), "w", encoding="utf-8")
    quiet = os.open(os.devnull, os.O_WRONLY)
    os.dup2(quiet, 1)
    os.dup2(quiet, 2)
    try:
        reply = main(sys.argv[1], sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else "")
    except ImportError:
        reply = {"error": "MOVIE_SONG_RUNTIME"}
    except MemoryError:
        reply = {"error": "MOVIE_SONG_MEMORY"}
    except Exception:
        reply = {"error": "MOVIE_SONG_WORDS"}
    json.dump(reply, answer, ensure_ascii=False)
    answer.flush()
    # A model's threads must not hold the process open.
    os._exit(0)
