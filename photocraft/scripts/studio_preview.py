"""Local development entry point. Does not update the installed app or invoke generation."""
import argparse
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from natural_shaping.__main__ import dispatch
from natural_shaping.errors import WorkflowError
from natural_shaping.face_controls import FEATURES, MIXES, SIDES, VISIBILITY
from natural_shaping.highp import _read_json
from natural_shaping.storage import file_digest


def absolute(s):
    return str(Path(s).absolute())


def request(args):
    kind = args.command
    if kind == "request":
        return _read_json(args.file)
    if kind == "raw-check":
        return dict(op="raw_capabilities")
    if kind == "raw":
        return dict(op="raw_prepare", source=args.source, job=args.job)
    if kind == "series":
        return dict(op="series_match", reference_before=args.before, reference_after=args.after)
    if kind == "face":
        keys = FEATURES + MIXES + tuple(s+"_eye_"+k for s in SIDES for k in ("size", "visibility"))
        return dict(op="face_liquify_preview", source=args.source, guides=args.guides, job=args.job,
                    mask=args.mask, parameters={k: getattr(args, k) for k in keys if getattr(args, k) is not None})
    if kind in ("storage", "pack"):
        if kind == "storage":
            return dict(op="project_storage_report", projects=args.projects)
        return dict(op="project_pack", projects=args.projects, destination=args.destination)
    if kind == "unpack":
        return dict(op="project_unpack", archive=args.archive, expected_sha256=args.sha256, destination=args.destination)
    if kind == "prepare":
        plan = _read_json(args.plan)
        for key in ("source", "sketch"):
            # An existing binding must never be replaced silently.
            if key+"_sha256" not in plan:
                plan[key+"_sha256"] = file_digest(Path(getattr(args, key)))
        return dict(op="highp_prepare", source=args.source, sketch=args.sketch, plan=plan, job=args.job)
    if kind == "review":
        return dict(op="highp_preview", prepared=args.prepared, plan_digest=args.plan_digest,
                    candidate=args.candidate, job=args.job, mask=args.mask, feather=args.feather)
    if kind == "export":
        return dict(op="highp_export", job=args.job, expected_sha256=args.sha256, destination=args.destination)
    return dict(op="capabilities")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("capabilities")
    sub.add_parser("raw-check")
    def cmd(name, *fields):
        op = sub.add_parser(name)
        for key in fields:
            op.add_argument(key, type=str if key in ("sha256", "plan_digest") else absolute)
        return op
    cmd("request", "file")
    cmd("raw", "source", "job")
    cmd("series", "before", "after")
    face = cmd("face", "source", "guides", "job")
    for k in FEATURES:
        face.add_argument("--"+k.replace("_", "-"), type=float, default=0., help="normalized value between -1 and 1")
    for side in SIDES:
        face.add_argument("--"+side+"-eye-size", type=float, help="override shared size on this image side [-1, 1]")
        face.add_argument("--"+side+"-eye-visibility", choices=VISIBILITY, help="auto by default, black mask always wins")
    for k in MIXES:
        face.add_argument("--"+k.replace("_", "-"), type=float, help="mix from 0 to 1, omit for automatic defaults")
    face.add_argument("--mask", type=absolute, help="native grayscale, black freezes pixels")
    cmd("storage").add_argument("projects", type=absolute, nargs="+")
    cmd("pack", "destination").add_argument("projects", type=absolute, nargs="+")
    cmd("unpack", "archive", "sha256", "destination")
    cmd("prepare", "source", "sketch", "plan", "job")
    preview = cmd("review", "prepared", "plan_digest", "candidate", "job")
    preview.add_argument("--mask", type=absolute)
    preview.add_argument("--feather", type=float, default=0)
    cmd("export", "job", "sha256", "destination")
    args = parser.parse_args()
    try:
        result = dispatch(request(args))
    except (OSError, WorkflowError, ValueError) as exc:
        print(json.dumps({"error": getattr(exc, "code", "io"), "message": str(exc)}, ensure_ascii=False),
              file=sys.stderr)
        return 1
    print(json.dumps(result, ensure_ascii=False, indent=2, allow_nan=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
