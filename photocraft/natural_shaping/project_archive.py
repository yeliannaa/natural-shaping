"""Deduplicated offline project snapshots. No links, in-place restoration, or deletion."""
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import tempfile
import zipfile

from .errors import WorkflowError
from .highp import _folder
from .interactive_preview import CACHE_FOLDER
from .pixel_review import checked_file
from .project import Project
from .storage import (_is_link_or_reparse, _publish_asset_no_replace, file_digest, project_lock)


def _invalid(message):
    raise WorkflowError("invalid_archive", message)


def _relative(name):
    reserved = getattr(os.path, "isreserved", lambda s: PureWindowsPath(s).is_reserved())
    if (not isinstance(name, str) or not name or "\\" in name or ":" in name
            or any(not p or p in (".", "..") or p.endswith((" ", ".")) or "\x00" in p
                   or reserved(p) for p in name.split("/"))):
        _invalid("项目中有不可移植的路径。")
    return name


def _roots(projects):
    if not isinstance(projects, list) or not 1 <= len(projects) <= 64:
        _invalid("请选择 1 至 64 个项目。")
    roots = [_folder(path).resolve() for path in projects]
    if len(set(roots)) != len(roots) or any(set(r.parents).intersection(roots) for r in roots):
        _invalid("不能重复添加或嵌套项目。")
    for root in roots:
        checked_file(root/"project.json")
    return roots


def _inventory(roots):
    files, blobs, cache_bytes, cache_count = [], {}, 0, 0
    for i, root in enumerate(roots):
        todo = [root]
        while todo:
            for p in sorted(todo.pop().iterdir()):
                if _is_link_or_reparse(p):
                    _invalid("项目包含链接，请先检查。")
                if p.is_dir():
                    todo.append(p)
                    continue
                if not p.is_file():
                    _invalid("只支持普通文件。")
                if p == root/".natural-shaping.lock":
                    continue
                if p.parent == root/CACHE_FOLDER and re.fullmatch(r"[a-f0-9]{64}\.png", p.name):
                    cache_bytes += p.stat().st_size
                    cache_count += 1
                    continue
                sha = file_digest(p)
                blobs.setdefault(sha, p)
                files.append({"project": i, "path": _relative(p.relative_to(root).as_posix()),
                              "bytes": p.stat().st_size, "sha256": sha})
        _check_project(root)
    gross = sum(f["bytes"] for f in files)
    unique = sum(p.stat().st_size for p in blobs.values())
    return files, blobs, {"file_count": len(files), "unique_count": len(blobs), "logical_bytes": gross,
                         "duplicate_logical_bytes": gross-unique, "cache_bytes": cache_bytes,
                         "cache_entries": cache_count, "cache_clear_operation": "fast_preview_clear",
                         "originals_deleted": False}


def _check_project(root):
    project = Project(root)
    for version in project.data["versions"]:
        project._integrity(version)


def project_storage_report(projects):
    """Logical sizes only. Physical savings depend on NTFS allocation and sharing."""
    return _inventory(_roots(projects))[2]


def _verify(z):
    if len(z.namelist()) != len(set(z.namelist())) or z.getinfo("index.json").file_size > 32*1024**2:
        _invalid("归档索引异常。")
    index = json.loads(z.read("index.json"))
    if (not isinstance(index, dict) or index["format"] != 1 or not isinstance(index["names"], list)
            or not 1 <= len(index["names"]) <= 64 or not isinstance(index["files"], list)):
        _invalid("归档版本或项目数量无效。")
    names, unique = set(), set()
    total = 0
    for f in index["files"]:
        key = (f["project"], _relative(f["path"]).casefold())
        if key in names or type(key[0]) is not int or not 0 <= key[0] < len(index["names"]):
            _invalid("重复路径或项目编号异常。")
        names.add(key)
        sha = f["sha256"]
        if not re.fullmatch("[0-9a-f]{64}", sha) or z.getinfo("data/"+sha).file_size != f["bytes"]:
            _invalid("归档内容与索引不符。")
        total += f["bytes"]
        if sha not in unique:
            with z.open("data/"+sha) as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != sha:
                    _invalid("归档校验失败。")
            unique.add(sha)
    if set(z.namelist()) != {"index.json"} | {"data/"+sha for sha in unique}:
        _invalid("归档包含未登记内容。")
    if any((i, "project.json") not in names for i in range(len(index["names"]))):
        _invalid("缺少项目清单。")
    return index, total


def project_pack(projects, destination):
    roots = _roots(projects)
    dest = _folder(destination, new=True)
    if dest.suffix != ".nsbundle" or any(dest.is_relative_to(r) for r in roots):
        _invalid("请在项目外新建 .nsbundle。")
    with ExitStack() as stack:
        for root in sorted(roots):
            stack.enter_context(project_lock(root))
        files, blobs, report = _inventory(roots)
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            work = Path(tmp)/"pending.zip"
            with zipfile.ZipFile(work, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=2) as z:
                z.writestr("index.json", json.dumps({"format": 1, "files": files,
                                                    "names": [r.name for r in roots]}, ensure_ascii=False))
                for sha, p in blobs.items():
                    z.write(p, "data/"+sha)
            with zipfile.ZipFile(work) as z:
                _verify(z)
            if _inventory(roots)[0] != files:
                _invalid("项目在归档期间发生变化。")
            _publish_asset_no_replace(work, dest)
    return {**report, "destination": str(dest), "bytes": dest.stat().st_size, "sha256": file_digest(dest)}


def project_unpack(archive, expected_sha256, destination):
    """Restore only into a fresh directory; old absolute external references stay external."""
    if not isinstance(expected_sha256, str) or not re.fullmatch("[0-9a-f]{64}", expected_sha256):
        _invalid("需要归档 SHA-256。")
    source, _ = checked_file(archive, expected_sha256)
    dest = _folder(destination, new=True)
    try:
        with zipfile.ZipFile(source) as z:
            index, total = _verify(z)
            if total + 1024**2 > shutil.disk_usage(dest.parent).free:
                _invalid("恢复所需空间不足。")
            dest.mkdir()
            roots = [dest/f"project-{i+1:02}" for i in range(len(index["names"]))]
            for f in index["files"]:
                p = roots[f["project"]] / f["path"]
                p.parent.mkdir(parents=True, exist_ok=True)
                with z.open("data/"+f["sha256"]) as src, p.open("xb") as dst:
                    shutil.copyfileobj(src, dst)
                checked_file(p, f["sha256"])
            for root in roots:
                _check_project(root)
    except (KeyError, ValueError, OSError, TypeError, AttributeError, zipfile.BadZipFile) as exc:
        _invalid("恢复中断，请保留原件并检查新目录。")
    return {"restored": [str(r) for r in roots], "names": index["names"], "files": len(index["files"])}
