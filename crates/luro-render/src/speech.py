"""Offline Piper synthesis. The parent only passes data over stdin."""
import base64
import json
import os
from pathlib import Path
import sys

import numpy as np
from piper_tts import PiperVoice, SynthesisConfig

root = Path(os.environ.get("LURO_VOICES", ".luro/voices"))
# Stable casting across projects. Model variant, English counterpart and pitch ratio.
voices = {
    "atlas": ("es_MX-claude-high", "en_US-ryan-medium", 0.93),
    "sol": ("es_ES-davefx-medium", "en_US-ryan-medium", 1.045),
    "luna": ("es_MX-ald-medium", "en_US-lessac-medium", 1.0),
    "iris": ("es_MX-ald-medium", "en_US-lessac-medium", 1.10),
    "sage": ("es_MX-ald-medium", "en_US-lessac-medium", 0.92),
    "shade": ("es_ES-davefx-medium", "en_US-ryan-medium", 0.85),
    "brann": ("es_MX-claude-high", "en_US-ryan-medium", 0.865),
    "volt": ("es_MX-claude-high", "en_US-lessac-medium", 1.12),
}
styles = {"neutral": (1, 1), "cinematic": (0.92, 0.97), "whisper": (0.90, 0.96),
          "shout": (1.06, 1.11), "angry": (1.12, 0.99), "happy": (1.08, 1.08), "sad": (0.86, 0.93)}


def translator(source):
    import ctranslate2
    path = root / ("en_es" if source == "en" else "translate-es_en-1_9")
    model = ctranslate2.Translator(str(path / "model"), device="cpu", intra_threads=4)

    def translate(tokens):
        return model.translate_batch([tokens], beam_size=4)[0].hypotheses[0]

    if source == "en":
        import sentencepiece
        sp = sentencepiece.SentencePieceProcessor(model_file=str(path / "sentencepiece.model"))
        return lambda text: sp.decode(translate(sp.encode(text, out_type=str)))
    from subword_nmt.apply_bpe import BPE
    from sacremoses import MosesTokenizer, MosesDetokenizer
    with (path / "bpe.model").open(encoding="utf-8") as codes:
        bpe = BPE(codes)
    tok, detok = MosesTokenizer(lang="es"), MosesDetokenizer(lang="en")

    def translate_es(text):
        tokens = bpe.process_line(tok.tokenize(text, return_str=True)).split()
        words = " ".join(translate(tokens)).replace("@@ ", "").split()
        return detok.detokenize(words)
    return translate_es


def synth(voice, text, style, speed, pitch):
    tempo, shift = styles[style]
    pitch *= shift
    cfg = SynthesisConfig(length_scale=pitch / (tempo * speed), noise_scale=0.48, noise_w_scale=0.48)
    samples, phones, offset = [], [], 0
    for chunk in voice.synthesize(text, syn_config=cfg, include_alignments=True):
        if not chunk.phoneme_alignments:
            raise ValueError("Voice needs phoneme alignment output. Run the Luro voice setup.")
        samples.append(chunk.audio_float_array)
        start = offset
        for phone in chunk.phoneme_alignments:
            end = start + int(phone.num_samples)
            phones.append(dict(start=start, end=end, sound=phone.phoneme))
            start = end
        offset += len(samples[-1])
    if not samples:
        raise ValueError("Empty dialogue")
    raw = np.concatenate(samples)
    rate = voice.config.sample_rate * pitch
    active = np.flatnonzero(np.abs(raw) > 0.018)
    if not len(active):
        raise ValueError("Silent dialogue")
    lo, hi = max(0, active[0]-500), min(len(raw), active[-1]+1400)
    if (hi-lo)/rate > 60:
        raise ValueError("Split long dialogue into lines under one minute")
    buf = np.interp(np.arange(lo, hi, rate/22050), np.arange(len(raw)), raw)
    for phone in phones:
        for k in ("start", "end"):
            phone[k] = round(float(np.clip(phone[k], lo, hi)-lo)/rate, 6)
    # Level matched dialogue and delivery-specific vocal processing.
    buf *= min(4, 0.148 / max(0.001, np.sqrt(np.mean(buf**2))))
    if style == "whisper":
        rng = np.random.default_rng(71)
        air = np.convolve(np.abs(buf), np.ones(110)/110, mode="same") * rng.normal(size=len(buf))
        buf = 0.47 * buf + 0.21 * np.diff(air, prepend=0)
    elif style in ("angry", "shout"):
        buf = np.tanh(buf * (1.95 if style == "shout" else 1.55))
    n = min(130, len(buf)//2)
    buf[:n] *= np.linspace(0, 1, n)
    buf[-n:] *= np.linspace(1, 0, n)
    pcm = (np.tanh(buf) * 31000).astype("<i2")
    return dict(text=text, phones=phones, duration=len(buf)/22050, pcm=base64.b64encode(pcm).decode("ascii"))


def main():
    req = json.load(sys.stdin)
    out, dub, last, voice = [], None, None, None
    for item in req:
        line = item["line"]
        text = line["text"]
        if item["source"] != item["language"]:
            if line["translation"].strip():
                text = line["translation"]
            else:
                if dub is None:
                    dub = translator(item["source"])
                text = dub(text)
        es, en, pitch = voices[item["voice"]]
        name = es if item["language"] == "es" else en
        if last != name:
            voice = PiperVoice.load(root / "models" / (name+".onnx"))
            last = name
        take = synth(voice, text, line["delivery"], line["speed"], pitch)
        take["key"] = item["key"]
        out.append(take)
    json.dump(out, sys.stdout, ensure_ascii=True)


if __name__ == "__main__":
    main()
