"""Build one local preview in a fresh folder, using one Python process per photo."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import sys
from time import perf_counter

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from natural_shaping.__main__ import dispatch


def digest(path):
    with path.open("rb") as src:
        return hashlib.file_digest(src, "sha256").hexdigest()


def dump(path, obj):
    with path.open("x", encoding="utf8") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)


def run(plan_file, dest):
    """Plan, preview and save a copy. Never adopt a version or mutate an old job."""
    cfg = json.loads(plan_file.read_text("utf-8-sig"))
    allowed = {"master", "donor", "target", "regions", "feather", "keep_color", "review", "style",
               "detail_mode", "repair_cores", "repair_kind", "sample_offset"}
    if not isinstance(cfg, dict) or cfg.keys() - allowed:
        raise ValueError("Unknown plan fields")
    keep = cfg.get("keep_color", False)
    detail = cfg.get("detail_mode", False)
    from natural_shaping.material_patch import LOCAL, validate_material
    kind = cfg.get("repair_kind")
    validate_material(kind, cfg.get("sample_offset"))
    if kind and (keep or detail):
        raise ValueError("Select a single material mode")
    if kind in LOCAL and "donor" in cfg:
        raise ValueError("Local material modes use the master only. Omit donor.")
    from natural_shaping.detail_fusion import validate_cores
    validate_cores(cfg.get("repair_cores"), detail)
    if not isinstance(detail, bool) or (keep and detail):
        raise ValueError("detail_mode must be boolean and cannot be used with keep_color")
    if not isinstance(keep, bool) or not isinstance(cfg.get("target"), str) or not cfg["target"].strip():
        raise ValueError("Specify a target and a boolean keep_color if needed")
    if not isinstance(cfg.get("regions"), list) or not cfg["regions"]:
        raise ValueError("Missing draft regions")
    paths = {}
    for name in (("master",) if kind in LOCAL else ("master", "donor")):
        paths[name] = (plan_file.parent / cfg[name]["file"]).resolve(strict=True)
        if digest(paths[name]) != cfg[name]["sha256"]:
            raise ValueError(name + " hash mismatch")
    dest = dest.resolve()
    dest.mkdir(exist_ok=False)
    project = dest / "job"
    steps = []

    def call(op, **args):
        start = perf_counter()
        result = dispatch(dict(op=op, project=str(project), **args))
        steps.append(dict(op=op, seconds=round(perf_counter()-start, 6)))
        return result

    base = call("create", source=str(paths["master"]))["current_version"]
    regions = list(cfg["regions"])
    draft = call("plan_preview", expected_version=base, regions=regions, inspect_margins=True)
    if draft["pixels_modified"]:
        raise RuntimeError("Draft modified source pixels")
    hints = [item["region"] for item in draft["margin_hints"]]
    preview = Path(draft["path"])
    proof = digest(preview)
    review = cfg.get("review")
    if hints and review is None:
        shutil.copyfile(preview, dest/"draft.png")
        result = dict(status="review_draft", draft_sha256=proof, suggestions=hints,
                      details=draft["margin_hints"], steps=steps)
        dump(dest/"result.json", result)
        return result
    if review is not None:
        if not isinstance(review, dict) or set(review) != {"draft_sha256", "include"}:
            raise ValueError("A review must specify draft_sha256 and include")
        selected = review["include"]
        if proof != review["draft_sha256"] or not isinstance(selected, list):
            raise ValueError("Draft does not match this review")
        for extra in selected:
            if extra not in hints or extra in regions:
                raise ValueError("Unrecognised or duplicate draft supplement")
            regions.append(extra)
    rect = [0, 0, *draft["native_size"]]
    goal = dict(id="local", kind="canvas", label="局部返修", target=cfg["target"],
                rect=rect, linked=[], protect=[], acceptance="本轮目标改善，保护区保持，接缝与结构经目视复核。")
    plan = call("treatment_prepare", expected_version=base, style=cfg.get("style", "highp"),
                objectives=[goal])["treatment"]["id"]
    call("treatment_confirm", expected_version=base, treatment_id=plan)
    job = call("prepare_patch", rect=rect, expected_version=base)["job"]["id"]
    mask = call("region_mask", job_id=job, expected_version=base, base_mask="empty",
                regions=regions, strokes=[])["mask"]["id"]
    donor = None
    if kind not in LOCAL:
        donor = call("import_candidate", job_id=job, image=str(paths["donor"]),
                     note="同构图局部素材")["candidate"]["id"]
    opts = {"tone": {"enabled": False}} if keep else {}
    response = call("patch_preview", candidate_id=donor, expected_version=base,
                    mask_id=mask, feather=cfg["feather"], adaptive=True, detail_mode=detail,
                    repair_cores=cfg.get("repair_cores"), repair_kind=kind,
                    sample_offset=cfg.get("sample_offset"), **opts)
    for name, path in paths.items():
        if digest(path) != cfg[name]["sha256"]:
            raise ValueError(name + " changed during preview")
    if not response["diagnostics"]["outside_mask_rgba_exact"]:
        raise RuntimeError("Mask protection check failed")
    png = dest/"preview.png"
    original = Path(response["version"]["image_path"])
    shutil.copyfile(original, png)
    checksum = digest(png)
    if checksum != digest(original):
        raise RuntimeError("Preview checksum mismatch")
    result = dict(status="preview", sha256=checksum, draft_sha256=proof, plan=cfg,
                  version=response["version"]["id"], diagnostics=response["diagnostics"],
                  regions=regions, base=base, steps=steps)
    dump(dest/"result.json", result)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan", type=Path)
    parser.add_argument("destination", type=Path, help="New folder for this trial")
    args = parser.parse_args()
    res = run(args.plan.resolve(), args.destination)
    print(json.dumps({"status": res["status"], "path": str(args.destination/"result.json")}, ensure_ascii=False))
    sys.exit(0 if res["status"] == "preview" else 2)
