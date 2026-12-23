"""Create a Luro shot from JSON or review an existing timeline. Python 3.10+, stdlib only."""
import argparse
import base64
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import uuid

ROOT = Path(__file__).resolve().parents[1]
STARTER = ROOT / "crates/luro-mcp/studio/shot.json"
SANCTUARY = ROOT / "examples/world3d/sanctuary"
MCP = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug" / (
    "luro-mcp.exe" if os.name == "nt" else "luro-mcp"
)


def call(name, **args):
    request = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
               "params": {"name": "luro_" + name, "arguments": args}}
    reply = json.loads(subprocess.check_output(
        [MCP], input=(json.dumps(request) + "\n").encode(), cwd=ROOT))
    if "error" in reply:
        raise RuntimeError(reply["error"])
    result = reply["result"]
    text = result["content"][0]["text"]
    if result.get("isError"):
        raise RuntimeError(f"luro_{name}: {text}")
    return json.loads(text), [part["data"] for part in result["content"] if part["type"] == "image"]


def write_json(path, obj):
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def create(out, recipe):
    # The recipe can only change the new copy, never an example or an arbitrary scene.
    scene = out / "scenes/main.lscene"
    scene.parent.mkdir()
    shutil.copyfile(SANCTUARY / "luro.toml", out / "luro.toml")
    shutil.copytree(SANCTUARY / "assets", out / "assets")
    shutil.copyfile(SANCTUARY / "scenes/duel.lscene", scene)
    write_json(out / "shot.json", recipe)
    direction = dict(recipe['direction'])
    if 'dialogue_duration' in direction:
        if {'cameras', 'camera_move', 'cuts', 'lens'} & direction.keys():
            raise ValueError('Choose dialogue coverage or manual camera controls')
        from luro_dialogue import direct
        direction.update(direct(direction.get('actors', []), recipe['score'].get('lines', []),
                                direction.pop('dialogue_duration')))
    if set(direction) - {"title", "autoplay", "camera_rail", "camera_move", "lens", "cameras", "actors", "cuts", "effects"}:
        raise ValueError("Unexpected direction fields. Keep scene_path and preview outside the recipe.")
    if not direction.get("cameras") and not direction.get("camera_move"):
        raise ValueError("Missing direction.cameras or direction.camera_move")
    call("direct_3d", scene_path=scene.as_posix(), **direction)
    call("score_3d", scene_path=scene.as_posix(), score=recipe["score"])
    return scene


def verify(video, fps, duration, stereo):
    probe = shutil.which("ffprobe")
    if not probe:
        return "ffprobe unavailable"
    streams = json.loads(subprocess.check_output([
        probe, "-v", "error", "-show_streams", "-of", "json", video["path"]
    ]))["streams"]
    picture = next(s for s in streams if s["codec_type"] == "video")
    if (any(int(picture[k]) != video[k] for k in ("width", "height"))
            or int(picture["nb_frames"]) != video["frames"]
            or abs(float(picture["duration"]) - duration) > 1 / fps + 0.001):
        raise RuntimeError(f"Unexpected picture dimensions or timing in {video['path']}")
    if stereo and not any(s["codec_type"] == "audio" and s.get("channels") == 2
                          and abs(float(s["duration"]) - duration) < 0.05 for s in streams):
        raise RuntimeError(f"Missing or mistimed stereo audio in {video['path']}")
    return "ok"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--recipe", type=Path, help="Shot JSON, defaults to the six-second example")
    source.add_argument("--scene", type=Path, help="Use a saved .lscene without modifying it")
    parser.add_argument("--out", type=Path, help="New folder, defaults to target/studio/<unique id>")
    parser.add_argument("--times", type=float, nargs="+", help="One to six preview times in seconds")
    parser.add_argument("--format", choices=("horizontal", "vertical", "both"))
    parser.add_argument("--framing", choices=("auto", "fit", "native"))
    parser.add_argument("--resolution", type=int, choices=(720, 1080))
    parser.add_argument("--fps", type=int, choices=range(1, 61), metavar="1..60")
    parser.add_argument("--export", action="store_true", help="Also render MP4 with FFmpeg")
    parser.add_argument("--wav", action="store_true", help="Also write the stereo mix")
    args = parser.parse_args()
    if not (ROOT / MCP).is_file():
        parser.error("Build the local server first: cargo build --locked -p luro-mcp")
    if args.scene and not args.scene.is_file():
        parser.error(f"Missing scene: {args.scene}")
    recipe = {} if args.scene else json.loads((args.recipe or STARTER).read_text("utf-8-sig"))
    if not args.scene and set(recipe) != {"direction", "score", "times", "export"}:
        parser.error("Expected direction, score, times and export in the recipe")
    settings = dict(format="both", framing="auto", resolution=720, fps=24)
    if set(recipe.get("export", {})) - settings.keys():
        parser.error("Only format, framing, resolution and fps are allowed in export")
    settings.update(recipe.get("export", {}))
    settings.update({k: v for k, v in vars(args).items() if k in settings and v is not None})
    out = (args.out or ROOT / "target/studio" / uuid.uuid4().hex[:10]).resolve()
    out.mkdir(parents=True, exist_ok=False)
    print(f"Output: {out}", file=sys.stderr, flush=True)
    scene = (args.scene or create(out, recipe)).resolve().as_posix()
    audio_args = {"wav_path": (out / "mix.wav").as_posix()} if args.wav else {}
    audio, _ = call("score_3d", scene_path=scene, preview=True, **audio_args)
    if not audio["ready"]:
        raise RuntimeError("Review the score and regenerate missing voice takes on a working copy")
    seconds = audio["seconds"]
    times = args.times or recipe.get("times") or [seconds * x for x in (0.1, 0.5, 0.9)]
    preview, images = call("direct_3d", scene_path=scene, preview=True, times=times,
                           format=settings["format"], framing=settings["framing"])
    if len(images) != len(times) * len(preview["sizes"]):
        raise RuntimeError("Unexpected number of storyboard frames")
    frames = []
    for i, encoded in enumerate(images):
        w, h = preview["sizes"][i // len(times)]
        label = "vertical" if h > w else "horizontal"
        index = i % len(times)
        path = out / f"{label}-{index+1:02}.png"
        path.write_bytes(base64.b64decode(encoded, validate=True))
        frames.append(dict(time=times[index], file=path.name))
    report = dict(scene_path=scene, seconds=seconds, frames=frames, actors=audio["actors"],
                  takes=audio["takes"], wav=audio["wav"], settings=settings, videos=[])
    write_json(out / "report.json", report)
    if args.export:
        result, _ = call("export_video", scene_path=scene,
                         output_path=(out / "film.mp4").as_posix(), **settings)
        score = audio["score"]
        stereo = bool(score["lines"] or score["beds"] or score["footsteps"] or preview["track"]["effects"])
        for video in result["videos"]:
            video["ffprobe"] = verify(video, settings["fps"], seconds, stereo)
        report["videos"] = result["videos"]
        write_json(out / "report.json", report)
    print(json.dumps(report, ensure_ascii=True))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, RuntimeError, subprocess.CalledProcessError) as exc:
        sys.exit(f"Studio: {exc}")
