"""Build a local series proof from real files and draft regions. No retouching or scoring."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sys
from urllib.parse import quote

from PIL import Image

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from natural_shaping.draft_routes import draft_routes


def _text(value):
    if not isinstance(value, str) or not value.strip():
        raise ValueError("Expected a nonempty string")
    return value


def _fields(record, allowed, required):
    if not isinstance(record, dict) or record.keys() - allowed or required - record.keys():
        raise ValueError(f"Invalid input. Required keys {sorted(required)}. Allowed keys {sorted(allowed)}.")


def _path(root, name):
    # Do not follow network/share URLs included in a review sheet.
    name = _text(name)
    if name.startswith(("//", "\\\\")) or "://" in name:
        raise ValueError("Use local files")
    path = (root / name).resolve(strict=True)
    if not path.is_file() or str(path).startswith(("//", "\\\\")):
        raise ValueError("Expected a local file")
    return path


def _read(path):
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
        stream.seek(0)
        with Image.open(stream) as image:
            if image.format not in {"JPEG", "PNG", "WEBP"} or getattr(image, "n_frames", 1) != 1:
                raise ValueError("Use a still JPEG, PNG or WebP image")
            if image.width * image.height > 24_000_000:
                raise ValueError("Use a smaller review image")
            size = list(image.size)
            if image.getexif().get(274, 1) in (5, 6, 7, 8):
                size.reverse()
            image.load()
    return {"sha256": digest, "size": size}


def _frame_ok(size, candidate):
    # Allow rounding in a rendered dimension only. This cannot detect a same-ratio recrop.
    w, h = size
    x, y = candidate
    return abs(w * y - x * h) <= 2 * max(w, h, x, y)


def assemble(plan, output):
    spec = json.loads(plan.read_text("utf-8-sig"))
    _fields(spec, {"title", "groups", "gallery"}, {"title", "groups"})
    groups = spec["groups"]
    if not isinstance(groups, list) or not 1 <= len(groups) <= 48:
        raise ValueError("Provide 1 to 48 groups")
    bank = {}
    # Assets are already resolved by _path. Use the same spelling on both sides
    # so Windows 8.3 aliases never turn a nearby image into a path via the home directory.
    output_folder = output.parent.resolve(strict=True)

    def local(path):
        return quote(Path(os.path.relpath(path, output_folder)).as_posix())

    def asset(record):
        if isinstance(record, str):
            record = {"path": record}
        _fields(record, {"path", "sha256"}, {"path"})
        path = _path(plan.parent, record["path"])
        if path not in bank:
            bank[path] = dict(_read(path), src=local(path))
        image = bank[path]
        if "sha256" in record and _text(record["sha256"]).lower() != image["sha256"]:
            raise ValueError(f"Image hash mismatch for {path.name}")
        return image

    result = {"title": _text(spec["title"]), "groups": []}
    if "gallery" in spec:
        gallery = _path(plan.parent, spec["gallery"])
        if gallery.suffix.lower() != ".html":
            raise ValueError("The optional gallery must be local HTML")
        result["gallery"] = local(gallery)
    for group in groups:
        required = {"title", "stages", "items"}
        _fields(group, required | {"note"}, required)
        labels = group["stages"]
        if not isinstance(labels, list) or not 2 <= len(labels) <= 5:
            raise ValueError("Provide labels for the source and 1 to 4 versions")
        labels = [_text(a) for a in labels]
        if len(set(labels)) != len(labels):
            raise ValueError("Duplicate stage")
        items = group["items"]
        if not isinstance(items, list) or not 2 <= len(items) <= 6:
            raise ValueError("Provide 2 to 6 related photos")
        view = {"title": _text(group["title"]), "stages": labels, "items": [],
                "note": _text(group["note"]) if "note" in group else "", "focus": True}
        ids = set()
        for row in items:
            req = {"id", "source", "versions", "cue"}
            _fields(row, req | {"regions", "same_frame"}, req)
            name = _text(row["id"])
            if name in ids:
                raise ValueError("Duplicate item in group")
            ids.add(name)
            versions = row["versions"]
            if not isinstance(versions, list) or len(versions) != len(labels) - 1:
                raise ValueError("Provide the same stages for each photo")
            files = [asset(row["source"])] + [asset(a) for a in versions]
            same = row.get("same_frame", False)
            if type(same) is not bool:
                raise ValueError("same_frame must be explicit boolean")
            focus = None
            if "regions" in row:
                check = draft_routes(files[0]["size"], row["regions"], same_frame=same)
                portraits = [r["rect"] for r in check["regions"] if r["kind"] == "portrait"]
                if same and len(portraits) == 1 and all(
                        _frame_ok(files[0]["size"], f["size"]) for f in files[1:]):
                    focus = portraits[0]
            if focus is None:
                view["focus"] = False
            view["items"].append({"id": name, "cue": _text(row["cue"]), "files": files, "region": focus})
        result["groups"].append(view)
    return result


def build(plan, output):
    if output.suffix.lower() != ".html":
        raise ValueError("Choose a new .html file")
    data = assemble(plan, output)
    template = Path(__file__).with_suffix(".html").read_text("utf-8")
    payload = json.dumps(data, ensure_ascii=False, separators=(",", ":")).replace("<", "\\u003c")
    page = template.replace("%%SERIES%%", payload)
    if output.is_file() and output.read_bytes() == page.encode("utf-8"):
        return data
    with output.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write(page)
    return data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    result = build(args.plan, args.output)
    print(json.dumps({"groups": len(result["groups"]), "pixels_modified": False,
                      "review_only": True, "focus_enabled": [g["focus"] for g in result["groups"]]}))
