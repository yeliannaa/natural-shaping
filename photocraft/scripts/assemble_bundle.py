"""Assemble a new version directory without replacing an existing installation."""
import argparse
import datetime
import hashlib
import importlib.metadata
import json
from pathlib import Path
import re
import shutil
import sys
from tempfile import TemporaryDirectory


UPSTREAM_ASSET_NOTICES = (
    "assets/app-icon/LICENSE.txt",
    "assets/dict/LICENSE-SCOWL.txt",
    "assets/fonts/OFL-Inter.txt",
    "assets/fonts/OFL-JetBrainsMono.txt",
    "assets/icons/LICENSE-lucide.txt",
    "assets/icons/LICENSE-noun-magnetic-lasso.txt",
    "assets/icons/LICENSE-symmetry-axes.txt",
    "crates/algo/data/LICENSE-libfacedetection.txt",
    "docs/brand/LICENSE-brand.txt",
)


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024*1024), b""):
            h.update(chunk)
    return h.hexdigest()


def populate(root, destination, gui, cli, core, source_commit=None, host_config=None, license_directory=None,
             upstream_source=None):
    shutil.copytree(core, destination)
    shutil.copy2(gui, destination / "photocraft.exe")
    config_path = host_config or root / "integration" / "upstream.json"
    build = json.loads(config_path.read_text("utf-8"))
    if source_commit or host_config:
        reference = json.loads((root / "integration" / "photocraft-windows.json").read_text("utf-8"))
        official = build.pop("official", reference)
        if official["tag"] != build["tag"] or sha(cli) != official["cli_sha256"]:
            raise ValueError("The reference CLI must match the pinned official PhotoCraft release.")
        build.update({"distribution": "photocraft-split-v1", "official": official,
                      "build_kind": "release-candidate" if source_commit else "local-build",
                      "integration_patch_sha256": sha(root / "integration" / build["integration_patch"])})
        if source_commit:
            build["source_commit"] = source_commit
        shutil.copy2(root / "scripts" / "Launch-Split-Natural-Shaping.cmd", destination / "Launch-Natural-Shaping.cmd")
        shutil.copy2(root / "scripts" / "Setup-Natural-Shaping.cmd", destination)
        shutil.copy2(root / "scripts" / "Start-Natural-Shaping.cmd", destination / "开始试修.cmd")
        readme = (root / "docs" / "photocraft-portable.md").read_text("utf-8")
        # The portable guide moves from docs/ to the root of the archive.
        readme = readme.replace("](../skills/", "](skills/")
        readme = re.sub(r"https://github\.com/storytold/photocraft/releases/download/[^)]+", official["download"], readme)
        readme = re.sub(r"(?<=PhotoCraft )v\d+\.\d+\.\d+\b", official["tag"], readme)
        readme = re.sub(r"(?<=storytold/photocraft/releases/tag/)v\d+\.\d+\.\d+\b", official["tag"], readme)
        (destination / "README.md").write_text(readme, encoding="utf-8")
        shutil.copytree(root / "skills" / "photocraft-natural-shaping", destination / "skills" / "photocraft-natural-shaping")
    else:
        build["build_kind"] = "native-test"
        shutil.copy2(cli, destination / "photocraft-cli.exe")
        shutil.copy2(root / "scripts" / "Launch-Natural-Shaping.cmd", destination)
        # The test build already contains its CLI and has no split-package installer.
        repo = "https://github.com/yeliannaa/natural-shaping/blob/main/photocraft/"
        (destination / "README.md").write_text(
            f"# 自然美型 · PhotoCraft {build['tag']} 本地联调版\n\n"
            "运行 `Launch-Natural-Shaping.cmd`，打开「自然美型 → 快速修图」。已带 CLI。\n\n"
            f"[构建与测试]({repo}BUILD.md) · [模型与数据](docs/model-calls.md) · [人脸液化](docs/face-warp.md)\n",
            encoding="utf-8")
        docs = destination / "docs"
        shutil.copytree(root / "docs", docs)
        for path in docs.glob("*.md"):
            text = path.read_text("utf-8")
            path.write_text(re.sub(r"\]\(\.\./(?=skills/|modules/)", f"]({repo}", text), encoding="utf-8")
    support = destination / "scripts"
    support.mkdir(exist_ok=True)
    shutil.copy2(root / "scripts" / "return_image_handoff.py", support)
    shutil.copy2(root / "LICENSE", destination / "NATURAL-SHAPING-LICENSE.txt")
    upstream_source = upstream_source or root / "vendor" / "photocraft"
    upstream = license_directory or upstream_source
    for name in ("LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "ATTRIBUTION.md"):
        if (upstream / name).is_file():
            shutil.copy2(upstream / name, destination / name)
    for folder in (upstream, upstream / "assets" / "fonts"):
        for license_file in folder.glob("OFL-*.txt"):
            shutil.copy2(license_file, destination)
    for relative in UPSTREAM_ASSET_NOTICES:
        source = upstream_source / relative
        if source.is_file():
            notice = destination / relative
            notice.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, notice)
    licenses = destination / "licenses"
    licenses.mkdir()
    for license_file in (root / "licenses").glob("*.txt"):
        shutil.copy2(license_file, licenses / license_file.name)
    python_license = Path(sys.base_prefix) / "LICENSE.txt"
    if python_license.is_file():
        shutil.copy2(python_license, licenses / "Python-LICENSE.txt")
    pillow = importlib.metadata.distribution("Pillow")
    for record in pillow.files or []:
        if ".dist-info/licenses/" in record.as_posix():
            origin = Path(pillow.locate_file(record))
            if origin.is_file():
                shutil.copy2(origin, licenses / ("Pillow-" + origin.name + ".txt"))
    for name in ("numpy", "opencv-python", "rawpy", "tifffile"):
        try:
            dependency = importlib.metadata.distribution(name)
        except importlib.metadata.PackageNotFoundError:
            continue
        for record in dependency.files or []:
            _, sub = record.as_posix().split(".dist-info/", 1) if ".dist-info/" in record.as_posix() else ("", "")
            if not sub or not ("LICENSE" in sub.upper() or "NOTICE" in sub.upper()):
                continue
            origin = Path(dependency.locate_file(record))
            if origin.is_file():
                loc = licenses / name / sub
                loc.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(origin, loc)
    support_files = ["Launch-Natural-Shaping.cmd", "scripts/return_image_handoff.py"]
    if build.get("distribution") == "photocraft-split-v1":
        support_files.extend(("Setup-Natural-Shaping.cmd", "开始试修.cmd"))
    build.update({"built_at_utc":datetime.datetime.now(datetime.timezone.utc).isoformat(),
                  "files":{name:sha(destination / name) for name in ("photocraft.exe", "photocraft-cli.exe", "natural-shaping-core.exe")
                           if (destination / name).is_file()},
                  "support_files":{name:sha(destination / name) for name in support_files},
                  "project_data":"../natural-shaping-user-data/projects"})
    (destination / "natural-shaping-build.json").write_text(json.dumps(build,indent=2),encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--photocraft", required=True, type=Path)
    parser.add_argument("--cli", required=True, type=Path)
    parser.add_argument("--core-directory", required=True, type=Path)
    parser.add_argument("--destination", required=True, type=Path)
    parser.add_argument("--public-source-commit", help="Build a split candidate from the specified clean source revision.")
    parser.add_argument("--host-config", type=Path, help="Assemble a split package for an additional pinned host.")
    parser.add_argument("--license-directory", type=Path, help="PhotoCraft source or official portable directory for license files.")
    parser.add_argument("--upstream-source", type=Path, help="Pinned PhotoCraft source for embedded-asset notices.")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    source_commit = args.public_source_commit
    if source_commit and not re.fullmatch(r"[0-9a-f]{40,64}", source_commit):
        raise SystemExit("A full Git source commit is required.")
    destination = args.destination.resolve()
    if destination.exists():
        raise SystemExit("Choose a new version directory; existing installations are preserved.")
    gui, cli, core = args.photocraft.resolve(strict=True), args.cli.resolve(strict=True), args.core_directory.resolve(strict=True)
    if destination.is_relative_to(core) or core.is_relative_to(destination):
        raise SystemExit("The runtime destination must be separate from the core build directory")
    if not gui.is_file() or not cli.is_file() or not (core / "natural-shaping-core.exe").is_file():
        raise SystemExit("Build the GUI, CLI and standalone core first")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix=".ns-package-", dir=destination.parent) as staging:
        runtime = Path(staging) / "runtime"
        populate(root, runtime, gui, cli, core, source_commit, args.host_config, args.license_directory,
                 args.upstream_source)
        if destination.exists():
            raise SystemExit("The selected version directory appeared during assembly.")
        runtime.rename(destination)
    print(json.dumps({"installed":str(destination),"runtime_megabytes":round(sum(p.stat().st_size for p in destination.rglob('*') if p.is_file())/1e6,1)}))


if __name__ == "__main__":
    main()
