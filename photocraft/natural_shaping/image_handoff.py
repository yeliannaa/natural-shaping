"""Read a PhotoCraft Image request, or publish the generated PNG into that request."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
from tempfile import NamedTemporaryFile


GUIDES = {"primary": "image-guide.png", "detail": "detail-guide.png", "preset": "model-guide.png"}
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def read_request(path):
    if path.name != "request.json" or path.is_symlink():
        raise ValueError("Choose the request.json copied by PhotoCraft.")
    path = path.resolve(strict=True)
    attempt = path.parent
    handoff = attempt.parent
    if handoff.name != "image-handoff" or not path.is_file() or path.stat().st_size > 64_000:
        raise ValueError("Invalid PhotoCraft Image request.")
    task = json.loads(path.read_text(encoding="utf-8"))
    role = task.get("role")
    guide_name = GUIDES.get(role) if isinstance(role, str) else None
    prompt = task.get("prompt")
    if (task.get("schema") != 1 or attempt.name != task.get("id") or guide_name is None
            or not attempt.name.startswith(role + "-") or task.get("guide") != guide_name
            or not isinstance(prompt, str) or not prompt.strip()):
        raise ValueError("Invalid PhotoCraft task identity, reference or prompt.")
    guide = handoff.parent / guide_name
    if guide.is_symlink() or not guide.is_file():
        raise ValueError("The task reference is missing.")
    with guide.open("rb") as stream:
        digest = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    if task.get("guide_sha256") != digest.hexdigest():
        raise ValueError("The reference changed after the task was copied.")
    return {"guide": str(guide), "prompt": prompt, "result": str(attempt / "result.png")}


def publish(image, destination):
    if not image.is_file() or image.stat().st_size > 128_000_000:
        raise ValueError("Use a generated PNG under 128 MB.")
    with image.open("rb") as source:
        header = source.read(24)
        if header[:16] != PNG_SIGNATURE + b"\x00\x00\x00\x0dIHDR" or len(header) != 24:
            raise ValueError("Use the PNG returned by Image.")
        width, height = struct.unpack(">II", header[16:])
        if not width or not height or width * height > 24_000_000:
            raise ValueError("The candidate dimensions are outside the supported range.")
        source.seek(0)
        with NamedTemporaryFile(dir=destination.parent, prefix="return-", suffix=".tmp", delete=False) as copy:
            temporary = Path(copy.name)
            try:
                shutil.copyfileobj(source, copy)
                copy.close()
                if os.name == "nt":
                    # Windows rename fails when a previous completion already exists.
                    temporary.rename(destination)
                else:
                    os.link(temporary, destination)
            finally:
                copy.close()
                temporary.unlink(missing_ok=True)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("request", type=Path)
    parser.add_argument("generated_png", type=Path, nargs="?")
    args = parser.parse_args(argv)
    try:
        request = read_request(args.request)
        if args.generated_png:
            publish(args.generated_png, Path(request["result"]))
            print(json.dumps({"result": request["result"]}))
        else:
            print(json.dumps(request))
    except (AttributeError, OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
