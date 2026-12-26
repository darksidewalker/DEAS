"""The sung words of one song with their times, as JSON, by local Qwen3 speech models; runs and exits.

Run by DEAS (src-tauri/src/movie_song_words.rs) with the managed environment's own Python, on the CPU and
offline; `transformers` there knows both models. Arguments: the forced aligner's folder, the speech
recognition's folder (or empty), the decoded song (mono, 16 kHz, 32-bit float), a language code (or empty) and
a text file with the song's known lyrics (or empty). Known lyrics are only placed in time; without them, or
when they belong to another song, the words are heard first. Standard output holds one JSON object,
{"words": [[start, end, text], ...]} or {"error": code}; nothing else, because the caller treats other
output as a failure.
"""
import json
import os
import sys

RATE = 16000
# The aligner is made for up to five minutes in one go. Hearing leaves lines out of long pieces (in pieces of four minutes
# the words were up to five seconds off), so it gets shorter ones, cut where the song is quiet.
LONGEST = 285
PIECE = 90
PIECE_LONGEST = 125


def physical_cores():
    try:
        import psutil
        return psutil.cpu_count(logical=False) or 1
    except Exception:
        return max(1, (os.cpu_count() or 2) // 2)


def pieces(audio, piece=PIECE, longest=PIECE_LONGEST, rate=RATE):
    """Start and end samples of the pieces: each cut lies at the quietest half second around where it is due."""
    import numpy as np
    out, start = [], 0
    while len(audio) - start > longest * rate:
        low, high = start + (piece - 20) * rate, start + (piece + 20) * rate
        step = rate // 2
        loud = [float(np.square(audio[k:k + step]).mean()) for k in range(low, high, step)]
        cut = low + loud.index(min(loud)) * step + step // 2
        out.append((start, cut))
        start = cut
    out.append((start, len(audio)))
    return out


def fits(spans):
    """Whether a text belongs to what is heard: words of another song all end where they start (measured: 97 of
    100, against 10 for the song's own)."""
    return bool(spans) and sum(end - start <= 0.01 for start, end, _ in spans) <= 0.5 * len(spans)


def words_of(spans, offset, seconds):
    """Words in order and inside the song, each at least a moment long."""
    out = []
    for start, end, text in spans:
        start = min(max(0.0, start + offset), seconds)
        if out:
            start = max(start, out[-1][0])
        out.append([round(start, 2), round(min(seconds, max(end + offset, start + 0.02)), 2), text])
    return out


def main(aligner, hearer, song, language, lyrics):
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", TOKENIZERS_PARALLELISM="false",
                      TRANSFORMERS_VERBOSITY="critical", CUDA_VISIBLE_DEVICES="")
    import warnings
    warnings.filterwarnings("ignore")
    import numpy as np
    import torch
    from transformers import AutoModelForMultimodalLM, AutoModelForTokenClassification, AutoProcessor
    torch.set_num_threads(physical_cores())
    try:
        kind = torch.bfloat16 if torch.cpu._is_avx512_bf16_supported() else torch.float32
    except AttributeError:
        kind = torch.float32
    audio = np.fromfile(song, dtype=np.float32)
    seconds = len(audio) / RATE
    known = ""
    if lyrics:
        with open(lyrics, encoding="utf-8") as file:
            known = file.read().strip()
    # Only the folders themselves, only safetensors, no code from them.
    options = {"local_files_only": True, "trust_remote_code": False}
    reader = AutoProcessor.from_pretrained(aligner, **options)
    placer = AutoModelForTokenClassification.from_pretrained(aligner, dtype=kind, use_safetensors=True, **options)

    def align(sound, text):
        # No language: Japanese and Korean would ask for packages the environment does not have.
        inputs, words = reader.prepare_forced_aligner_inputs(audio=sound, transcript=text)
        inputs = inputs.to("cpu", kind)
        with torch.inference_mode():
            logits = placer(**inputs).logits
        spans = reader.decode_forced_alignment(logits=logits, input_ids=inputs["input_ids"], word_lists=words,
                                               timestamp_token_id=placer.config.timestamp_token_id)[0]
        return [(float(s["start_time"]), float(s["end_time"]), s["text"]) for s in spans]

    if known and seconds <= LONGEST:
        spans = align(audio, known)
        if fits(spans):
            return {"words": words_of(spans, 0.0, seconds)}
    if not hearer:
        return {"error": "MOVIE_SONG_OTHER" if known and seconds <= LONGEST else "MOVIE_SONG_HEAR"}
    listener = AutoProcessor.from_pretrained(hearer, **options)
    model = AutoModelForMultimodalLM.from_pretrained(hearer, dtype=kind, use_safetensors=True, **options)
    out = []
    for start, end in pieces(audio):
        sound = audio[start:end]
        inputs = listener.apply_transcription_request(audio=sound, **({"language": language} if language else {}))
        inputs = inputs.to("cpu", kind)
        with torch.inference_mode():
            ids = model.generate(**inputs, max_new_tokens=int(len(sound) / RATE * 8) + 64)
        text = listener.decode(ids[:, inputs["input_ids"].shape[1]:], return_format="parsed")[0]
        text = (text.get("transcription") or "").strip() if isinstance(text, dict) else str(text).strip()
        if text:
            out += words_of(align(sound, text), start / RATE, seconds)
    return {"words": out}


if __name__ == "__main__":
    # Libraries may write to either stream: only the answer goes to the real standard output.
    answer = os.fdopen(os.dup(1), "w", encoding="utf-8")
    quiet = os.open(os.devnull, os.O_WRONLY)
    os.dup2(quiet, 1)
    os.dup2(quiet, 2)
    try:
        reply = main(*(sys.argv[1:6] + [""] * 5)[:5])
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
