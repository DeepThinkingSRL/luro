"""Montaje de La tercera luz. Ejecutar desde la raíz del repositorio."""
from pathlib import Path
import json
import subprocess as sp
import sys
import wave

import numpy as np

OUT = Path("examples/world3d/sanctuary/La-tercera-luz")
VERTICAL = "--vertical" in sys.argv
TMP = Path("target/tl/vertical" if VERTICAL else "target/tl")
RATE = 44100
NAME = "La-tercera-luz" + ("-vertical" if VERTICAL else "")
MCP = Path("target/debug/luro-mcp" + (".exe" if sys.platform == "win32" else ""))


def call(tool, **args):
    msg = dict(jsonrpc="2.0", id=1, method="tools/call",
               params=dict(name="luro_" + tool, arguments=args))
    response = json.loads(sp.check_output([MCP], input=(json.dumps(msg) + "\n").encode()))
    if "error" in response:
        raise RuntimeError(response["error"])
    result = response["result"]
    body = result["content"][0]["text"]
    if result.get("isError"):
        raise RuntimeError(body)
    return json.loads(body)


def timestamp(seconds):
    s, ms = divmod(round(seconds * 1000), 1000)
    return f"00:{s // 60:02}:{s % 60:02},{ms:03}"


def score(act, speech):
    # Cuerdas, arpa, percusión y la respuesta de las campanas.
    rng = np.random.default_rng(87 + act)
    buf = np.zeros((60 * RATE, 2), np.float32)

    def note(start, midi, length, volume, pan=0, timbre="pad"):
        first = round(start * RATE)
        part = buf[first:first + round(length * RATE)]
        t = np.arange(len(part)) / RATE
        phase = 2 * np.pi * 440 * 2 ** ((midi-69)/12) * t
        if timbre == "pad":
            wavelet = sum(np.sin(phase * detune + .12*np.sin(30*t) + rng.uniform(0, 6))
                          for detune in (.996, 1, 1.004)) * .45
            wavelet += .20*np.sin(phase*2) + .075*np.sin(phase*3)
            env = np.minimum(t/1.05, 1) * np.minimum((length-t)/1.7, 1)
        elif timbre == "drum":
            wavelet = np.sin(phase - 12*np.exp(-38*t)) + .19*rng.normal(size=len(t))*np.exp(-43*t)
            env = np.exp(-6*t)
        else:
            bell = timbre == "bell"
            wavelet = np.sin(phase) + np.exp(-3*t) * (
                .32*np.sin(phase*2.003) + .14*np.sin(phase*(4.13 if bell else 3.001)))
            env = np.exp(-t * (3.7/length if bell else 2.4))
        env *= np.clip(t/.009, 0, 1) * np.clip((length-t)/.085, 0, 1)
        part += (wavelet*env*volume)[:, None] * np.sqrt([1-pan, 1+pan])

    chords = dict(d=[38, 50, 57, 65], b=[34, 50, 53, 62], c=[36, 48, 55, 64],
                  f=[41, 48, 57, 65], g=[31, 50, 58, 67], a=[33, 49, 57, 64],
                  D=[38, 50, 57, 66], G=[31, 50, 59, 67], s=[38, 50, 57, 64])
    progression = ["sdbfcgbdcgas", "dbdgdbagdbas", "sbfcgbdfbgas",
                   "dgdbagdba---", "bdgs--GDsGaD"][act-1]
    for i, key in enumerate(progression):
        if key == "-":
            continue
        chord = chords[key]
        start = i * 5
        for j, pitch in enumerate(chord):
            note(start+.07*j, pitch, 6.5, [.038, .023, .019, .016][j], [0, -.45, .47, -.21][j])
        if act in (1, 3, 5) and i % 3 != 1:
            for k, j in enumerate([1, 2, 3, 2]):
                note(start+.44+.625*k, chord[j]+12, 2.1, .042-.005*k, .38-.24*k, "harp")
        if act in (2, 4):
            for beat in ([0, 2.5, 3.75] if act == 2 else [0, .94, 1.25, 2.5, 3.125, 4.375]):
                note(start+beat, 33 if beat % 1.25 == 0 else 38, 1, .11 if act == 4 else .055, 0, "drum")

    calls = [[6.8, 33.1], [9.27], [41.3], [], []][act-1]
    motifs = [(t, t+.57, t+1.17) for t in calls]
    if act == 4:
        motifs.extend([(28.84, 29.65, 30.42), (58.18,)])
    if act == 5:
        motifs.extend([(13.64, 14.21), (29, 29.57, 32.19), (56.6, 57.17, 57.77)])
        for j, pitch in enumerate([50, 57, 62, 66, 69, 74, 81]):
            note(36.28+j*.095, pitch, 3.5, .06, (j-3)*.22, "bell")
    for times in motifs:
        for j, pos in enumerate(times):
            midi = [74, 81, 86][j]
            length = .63 if j < 2 else 2.45
            note(pos, midi, length, .125, [-.32, .32, 0][j], "bell")
            note(pos+.16, midi-12, length+.26, .036, [.45, -.45, .1][j], "bell")

    duck = np.ones(len(buf), np.float32)
    for a, b in speech:
        x, y = max(0, int((a-.22)*RATE)), min(len(buf), int((b+.39)*RATE))
        t = np.arange(x, y) / RATE
        duck[x:y] = np.minimum(duck[x:y], .42+.58*np.clip(np.maximum((a-t)/.22, (t-b)/.39), 0, 1))
    return buf * duck[:, None]


def assemble():
    chapters = [";FFMETADATA1", "title=La tercera luz"]
    captions, files = [], []
    with wave.open(str(TMP/"mezcla.wav"), "wb") as wav:
        wav.setparams((2, 2, RATE, 0, "NONE", "NONE"))
        for n in range(1, 6):
            direction = json.loads((OUT/f"{n:02}"/"direccion.json").read_text("utf-8"))
            scene = direction["scene_path"]
            clip = TMP/f"cap{n}.mp4"
            info = call("score_3d", scene_path=scene)
            if not info["ready"] or abs(info["seconds"]-60) > .001:
                raise ValueError(f"Revisar las voces y la duración de {scene}")
            if "--cache" not in sys.argv or not clip.exists():
                new = TMP/f"cap{n}-nuevo.mp4"
                result = call("export_video", scene_path=scene, output_path=new.as_posix(),
                              format="vertical" if VERTICAL else "horizontal",
                              resolution=1080, framing="auto", fps=24)
                if result["frames"] != 1440:
                    raise ValueError(result)
                new.replace(clip)
            offset = (n-1)*60
            chapters += ["[CHAPTER]", "TIMEBASE=1/1000", f"START={offset*1000}",
                         f"END={n*60000}", "title=" + direction["title"]]
            files += [f"file '{clip.name}'", "duration 60.0"]
            speech = []
            lines = info["score"]["lines"]
            for i, (line, take) in enumerate(zip(lines, info["takes"], strict=True)):
                a = line["time"]
                b = a + take["seconds"]
                speech.append((a, b))
                limit = lines[i+1]["time"]-.06 if i+1 < len(lines) else 60
                end = min(limit, max(a+1.2, b+.16))
                txt = take["spoken"]
                if len(txt) > 41:
                    words = txt.split()
                    splits = [(" ".join(words[:j]), " ".join(words[j:])) for j in range(1, len(words))]
                    top, bottom = min(splits, key=lambda pair: abs(len(pair[0])-len(pair[1]))
                                      - 10 * pair[0].endswith((".", ",", "?", "!")))
                    txt = top + "\n" + bottom
                captions.append(f"{len(captions)+1}\n{timestamp(offset+a)} --> {timestamp(offset+end)}\n{txt}\n")
            data = sp.check_output(["ffmpeg", "-v", "error", "-i", clip, "-vn",
                                    "-ar", str(RATE), "-ac", "2", "-f", "f32le", "-"])
            audio = np.frombuffer(data, "<f4").reshape(-1, 2)[:60*RATE]
            if len(audio) < 60*RATE:
                audio = np.pad(audio, ((0, 60*RATE-len(audio)), (0, 0)))
            mix = .97*np.tanh(1.15*audio + score(n, speech))
            mix[:1300] *= np.linspace(0, 1, 1300)[:, None]
            fade = 66000 if n == 5 else 7000
            mix[-fade:] *= np.linspace(1, 0, fade)[:, None]
            wav.writeframes((mix*32767).astype("<i2").tobytes())
            print(n, direction["title"], len(lines), "tomas", flush=True)

    (TMP/"concat.txt").write_text("\n".join(files), encoding="utf8")
    (TMP/"chapters.txt").write_text("\n".join(chapters), encoding="utf8")
    (OUT/f"{NAME}.srt").write_text("\n".join(captions), encoding="utf8")


def encode():
    title = "titulo-vertical.ass" if VERTICAL else "titulo.ass"
    filters = f"setpts=N/(24*TB),ass={OUT.as_posix()}/{title},fade=in:0:14,fade=out:7164:35"
    video = TMP/f"{NAME}-salida.mp4"
    sp.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0",
            "-i", TMP/"concat.txt", "-i", TMP/"mezcla.wav", "-i", OUT/f"{NAME}.srt",
            "-f", "ffmetadata", "-i", TMP/"chapters.txt",
            "-map", "0:v:0", "-map", "1:a:0", "-map", "2:s:0",
            "-map_metadata", "3", "-map_chapters", "3", "-vf", filters,
            "-c:v", "libx264", "-threads", "6", "-preset", "veryfast", "-crf", "18",
            "-pix_fmt", "yuv420p", "-r", "24", "-c:a", "aac", "-b:a", "192k",
            "-c:s", "mov_text", "-metadata:s:s:0", "language=spa", "-metadata:s:a:0",
            "language=spa", "-disposition:s:0", "0", "-movflags", "+faststart",
            "-t", "300", video], check=True)
    video.replace(OUT/f"{NAME}.mp4")


if __name__ == "__main__":
    TMP.mkdir(exist_ok=True, parents=True)
    assemble()
    encode()
