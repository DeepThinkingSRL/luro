"""Prepare the optional offline voice studio in .luro/voices. Run once with Python 3.12."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import urllib.request
import venv
import zipfile

ROOT = Path(os.environ.get("LURO_VOICES", Path(__file__).resolve().parents[1] / ".luro/voices")).resolve()
PY = ROOT / ("env/Scripts/python.exe" if os.name == "nt" else "env/bin/python")
VOICES = ("es_MX-claude-high", "es_ES-davefx-medium", "es_MX-ald-medium",
          "en_US-lessac-medium", "en_US-ryan-medium")
PAIRS = {"es_en-1_9": "translate-es_en-1_9", "en_es-1_0": "en_es"}


def models():
    import onnx
    from piper_tts.patch_voice_with_alignment import add_alignment_output
    from piper_tts.download_voices import download_voice

    dest = ROOT / "models"
    dest.mkdir(exist_ok=True)
    for voice in VOICES:
        target = dest / (voice + ".onnx")
        config = dest / (voice + ".onnx.json")
        if target.is_file() and config.is_file():
            continue
        with TemporaryDirectory(dir=ROOT) as tmp:
            download_voice(voice, Path(tmp))
            model = onnx.load(str(Path(tmp) / target.name))
            if len(model.graph.output) == 1:
                add_alignment_output(model)
            onnx.save(model, str(target))
            config.write_bytes((Path(tmp) / config.name).read_bytes())
    for pair, folder in PAIRS.items():
        target = ROOT / folder
        if (target / "model/model.bin").is_file() and list(target.glob("*.model")):
            continue
        with TemporaryDirectory(dir=ROOT) as tmp:
            archive = Path(tmp) / "translate.zip"
            with urllib.request.urlopen(f"https://argos-net.com/v1/translate-{pair}.argosmodel", timeout=180) as src:
                with archive.open("wb") as f:
                    shutil.copyfileobj(src, f)
            with zipfile.ZipFile(archive) as z:
                for info in z.infolist():
                    relative = Path(info.filename)
                    if info.is_dir() or not relative.parts or relative.parts[0] != folder:
                        continue
                    if len(relative.parts) < 2 or relative.parts[1] == "stanza":
                        continue
                    path = (ROOT / relative).resolve()
                    if not path.is_relative_to(target):
                        raise ValueError("Unexpected model path")
                    path.parent.mkdir(parents=True, exist_ok=True)
                    with z.open(info) as src, path.open("wb") as f:
                        shutil.copyfileobj(src, f)
    print("Voice studio ready:", ROOT)


if __name__ == "__main__":
    if sys.argv[1:] == ["--models"]:
        models()
    else:
        ROOT.mkdir(parents=True, exist_ok=True)
        packages = ["piper-tts==1.9.2", "onnx==1.24.0", "ctranslate2==4.9.4",
                    "sentencepiece==0.2.3", "subword-nmt==0.3.8", "sacremoses==0.2.0"]
        if not PY.exists():
            venv.create(ROOT / "env", with_pip=True)
        if shutil.which("uv"):
            subprocess.run(["uv", "pip", "install", "--python", str(PY), *packages], check=True)
        else:
            subprocess.run([str(PY), "-m", "pip", "install", *packages], check=True)
        subprocess.run([str(PY), "-I", str(Path(__file__).resolve()), "--models"], check=True)
