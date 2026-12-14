"""Read-only inspection of supplied paths on a bound 8-bit L coverage mask.

Prints evidence and diagnostic locations. It cannot identify the object under a
path or certify an image. Only explicit command-line paths are opened.
"""
import argparse
import hashlib
import json
from pathlib import Path
import sys

from PIL import Image


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def read(path):
    data = json.loads(path.read_text(encoding="utf-8-sig"))
    require(isinstance(data, dict), "expected a JSON object")
    return data


def integer(value, low, high):
    return type(value) is int and low <= value <= high


def samples(vertices, closed, size):
    """Trace polygon segments on pixel centres, without counting shared corners twice."""
    w, h = size
    require(isinstance(vertices, list) and 2 <= len(vertices) <= 8192, "invalid point count")
    for pt in vertices:
        require(isinstance(pt, list) and len(pt) == 2 and
                integer(pt[0], 0, w-1) and integer(pt[1], 0, h-1),
                "points must be integer pixel centres inside the oriented source")
    points = vertices[:]
    if closed and points[-1] == points[0]:
        points.pop()
    require(len({tuple(p) for p in points}) >= (3 if closed else 2), "degenerate path")
    require(closed or points[0] != points[-1], "use closed=true for a loop")
    if closed:
        points.append(points[0])
    result = []
    for (x, y), (u, v) in zip(points, points[1:]):
        n = max(abs(u-x), abs(v-y))
        require(n > 0, "duplicate adjacent vertices")
        require(len(result)+n <= 500000, "path too long, split into visible sections")
        result.extend(((x*(n-i)+u*i+n//2)//n, (y*(n-i)+v*i+n//2)//n) for i in range(n))
    if not closed:
        result.append(tuple(points[-1]))
    return result


def longest(flags, coords, closed):
    """Find the longest run to inspect, including the seam of a closed path."""
    n = len(flags)
    best = run = end = 0
    for i in range(n*2 if closed else n):
        run = min(n, run+1) if flags[i % n] else 0
        if run > best:
            best, end = run, i
    if not best:
        return None
    return {"samples": best, "start": coords[(end-best+1) % n], "end": coords[end % n],
            "crosses_origin": end >= n or (closed and best == n)}


def trace(mask, spec):
    require(isinstance(spec, dict), "path must be an object")
    require(not set(spec).difference({"name", "expect", "closed", "radius", "level", "points"}),
            "unknown path option")
    name = spec.get("name")
    expect = spec.get("expect")
    radius, level = spec.get("radius", 0), spec.get("level", 128)
    closed = spec.get("closed", False)
    require(isinstance(name, str) and name.strip(), "missing path name")
    require(expect in ("keep", "clear"), "expect must be keep or clear")
    require(type(closed) is bool and integer(radius, 0, 16) and integer(level, 1, 255),
            "invalid closed, radius or level")
    coords = samples(spec.get("points"), closed, mask.size)
    pixels = mask.load()
    w, h = mask.size
    bad, nearby = [], []
    offsets = [(i, j) for i in range(-radius, radius+1) for j in range(-radius, radius+1)
               if i*i+j*j <= radius*radius]
    for x, y in coords:
        centre = pixels[x, y] >= level
        present = centre or any(pixels[x+i, y+j] >= level for i, j in offsets
                                if 0 <= x+i < w and 0 <= y+j < h)
        bad.append(not present if expect == "keep" else present)
        nearby.append(bool(present and not centre))
    return {"name": name, "expect": expect, "radius_px": radius, "level": level,
            "closed": closed, "samples": len(coords), "flagged": sum(bad),
            "longest_flagged": longest(bad, coords, closed),
            "nearby_only": sum(nearby), "longest_nearby_only": longest(nearby, coords, closed)}


def inspect(source, mask_path, plan_path, report_path=None):
    plan = read(plan_path)
    require(not set(plan).difference({"source_sha256", "size", "mask_sha256", "paths"}),
            "unknown plan option")
    src_id, mask_id = sha(source), sha(mask_path)
    require(plan.get("source_sha256") == src_id, "source hash mismatch")
    require(source.resolve() != mask_path.resolve(), "source and mask must be separate files")
    with Image.open(source) as img:
        orientation = img.getexif().get(274, 1)
        require(orientation in range(1, 9), "invalid EXIF orientation")
        native = list(img.size)
        size = native[::-1] if orientation in (5, 6, 7, 8) else native
    require(plan.get("size") == size and all(type(v) is int for v in plan["size"]),
            "oriented dimensions mismatch")
    if report_path is not None:
        report = read(report_path)
        rows = report.get("inputs")
        require(isinstance(rows, list), "invalid mask-run inputs")
        matching = [r for r in rows if isinstance(r, dict) and
                    r.get("source_sha256_before") == src_id and r.get("mask_sha256") == mask_id]
        require(matching, "no matching source and mask in report")
        require(any(r.get("source_unchanged") is True and r.get("source_sha256_after") == src_id
                    and r.get("source_stored_size") == native and r.get("source_exif_orientation") == orientation
                    and r.get("inference_size") == size and r.get("mask_size") == size
                    and r.get("mask_mode") == "L" and r.get("mask_bit_depth") == 8 for r in matching),
                "missing completed entry or inconsistent report metadata")
    if report_path is None or "mask_sha256" in plan:
        require(plan.get("mask_sha256") == mask_id, "mask hash missing or mismatched")
    paths = plan.get("paths")
    require(isinstance(paths, list) and 1 <= len(paths) <= 200, "supply one or more paths")
    with mask_path.open("rb") as raw:
        header = raw.read(26)
        require(header[12:16] == b"IHDR" and header[24:26] == bytes([8, 0]),
                "expected grayscale PNG with native 8-bit samples")
    with Image.open(mask_path) as img:
        require(img.format == "PNG" and img.mode == "L" and list(img.size) == size
                and getattr(img, "n_frames", 1) == 1 and img.getexif().get(274, 1) == 1
                and "transparency" not in img.info, "need oriented, single, plain 8-bit L PNG")
        img.load()
        results = [trace(img, s) for s in paths]
    require(len({r["name"] for r in results}) == len(results), "duplicate path names")
    require(sha(source) == src_id and sha(mask_path) == mask_id, "input changed during inspection")
    return {"status": "visual_review_required", "source_sha256": src_id, "mask_sha256": mask_id,
            "size": size, "source_orientation": orientation,
            "binding": "mask-run entry" if report_path else "user-supplied pair",
            "report_status": report.get("status", "unknown") if report_path else None,
            "paths": results}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("source", "mask", "plan", "report"):
        parser.add_argument("--"+name, type=Path, required=name != "report")
    args = parser.parse_args()
    try:
        print(json.dumps(inspect(args.source, args.mask, args.plan, args.report), ensure_ascii=True, indent=2))
        return 0
    except (OSError, ValueError, TypeError, KeyError, Image.DecompressionBombError, SyntaxError) as exc:
        print(json.dumps({"status": "invalid_input", "error": str(exc)}, ensure_ascii=True), file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
