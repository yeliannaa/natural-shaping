"""Exercise the distributed executable, not just Python imports, on synthetic art."""
from __future__ import annotations
import argparse
import datetime
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time
from PIL import Image, ImageChops, ImageDraw


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--core", required=True, type=Path)
    parser.add_argument("--photocraft-cli", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    root = (args.output or repo / "test-output" / ("core-" + stamp)).resolve()
    root.mkdir(parents=True, exist_ok=False)
    project = root / "合成示例项目"
    rows = []

    def call(op, **params):
        request = {"op": op, **params}
        if op != "capabilities":
            request["project"] = str(project)
        started = time.perf_counter()
        process = subprocess.run([str(args.core.resolve()), "request"],
                                 input=json.dumps(request, ensure_ascii=False).encode("utf-8"),
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=180)
        response = json.loads(process.stdout)
        rows.append({"op": op, "ok": response.get("ok"), "seconds": round(time.perf_counter()-started, 3)})
        if not response.get("ok") or process.returncode:
            raise RuntimeError(response)
        return response["result"]

    image = Image.new("RGB", (960, 1280), "#172139")
    draw = ImageDraw.Draw(image)
    for y in range(0, 1280, 80):
        for x in range(0, 960, 80):
            draw.rectangle((x, y, x+78, y+78), fill=(22+x//12, 30+y//16, 60))
    draw.rounded_rectangle((200, 180, 760, 1100), 50, fill="#9abbcb")
    draw.ellipse((330, 260, 630, 560), fill="#e5c4ae")
    draw.line((0, 900, 960, 900), fill="#ffd785", width=5)
    source = root / "合成校准图.png"
    image.save(source)
    source_hash = hashlib.sha256(source.read_bytes()).hexdigest()
    call("capabilities")
    status = call("create", source=str(source), name="坐标与交付验证")
    base = status["current_version"]
    plan = call("plan", summary="仅调整指定合成色块，保护轮廓与背景水平线。",
                risks=[{"id":"edges", "label":"局部边缘与背景水平线保持完整"}])["plan"]
    call("confirm_plan", plan_id=plan["id"])
    job = call("prepare_patch", expected_version=base, rect=[340, 600, 280, 320],
               padding=[40, 40, 40, 40])["job"]
    with Image.open(job["input_path"]) as opened:
        candidate = opened.convert("RGBA")
    ImageDraw.Draw(candidate).rounded_rectangle((65, 65, 290, 340), 30, fill="#aed7cf")
    generated = root / "外部候选.png"
    candidate.save(generated)
    imported = call("import_candidate", job_id=job["id"], image=str(generated))["candidate"]
    result = call("composite", candidate_id=imported["id"], mask=job["mask_path"],
                  feather=8, opacity=.85, expected_version=base)["version"]
    assert call("status")["current_version"] == base, "Composite must not silently adopt"
    version = result["id"]
    call("adopt", version_id=version, expected_version=base)
    call("risk", version_id=version, id="edges", label="局部边缘与背景水平线保持完整", state="passed")
    call("review", version_id=version, section="visual", state="passed", notes="Synthetic fixture checked")
    call("review", version_id=version, section="user", state="accepted", notes="Test fixture only")
    preview = call("preview", version_id=version, max_height=720)
    assert preview["height"] == 720
    png = call("export", version_id=version, destination=str(root / "PNG交付"), format="PNG")
    call("export", version_id=version, destination=str(root / "JPEG交付"), format="JPEG")
    with Image.open(png["path"]) as opened:
        final = opened.convert("RGBA")
    protected = Image.new("L", image.size, 255)
    ImageDraw.Draw(protected).rectangle((340, 600, 619, 919), fill=0)
    diff = ImageChops.difference(image.convert("RGBA"), final)
    for channel in diff.split():
        assert ImageChops.multiply(channel, protected).getbbox() is None
    psd = None
    if args.photocraft_cli:
        psd = call("export_psd", version_id=version, destination=str(root / "PSD交付"),
                   cli=str(args.photocraft_cli.resolve()), timeout=120)
        assert Path(psd["path"]).is_file()
    assert hashlib.sha256(source.read_bytes()).hexdigest() == source_hash
    report = {"passed": True, "requests": rows, "request_count": len(rows),
              "core_sha256":hashlib.sha256(args.core.read_bytes()).hexdigest(),
              "source_unchanged": True, "outside_edit_rect_rgba_exact": True,
              "project": str(project), "final_version": version,
              "png": png["path"], "psd": psd["path"] if psd else None,
              "scope": "Packaged executable + synthetic image; not aesthetic acceptance"}
    (root / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({"passed": True, "requests":len(rows), "report":str(root / 'report.json')}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
