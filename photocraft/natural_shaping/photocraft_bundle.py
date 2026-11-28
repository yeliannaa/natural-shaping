"""Install a pinned official CLI alongside the add-on and launch its managed runtime."""

import argparse
import ctypes
from ctypes import wintypes
from hashlib import file_digest, sha256
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import NamedTemporaryFile
from zipfile import ZipFile

from .storage import _is_link_or_reparse


MANIFEST = "natural-shaping-build.json"
CLI = "photocraft-cli.exe"
GUI = "photocraft.exe"
CORE = "natural-shaping-core.exe"
DIST = "photocraft-split-v1"
MANAGED_DIRECTORY = re.compile(r"(?:photocraft-natural-shaping-|natural-shaping-)\d[0-9a-z.\-]*", re.I)


def file_hash(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def read_json(path):
    if not path.is_file() or _is_link_or_reparse(path) or path.stat().st_size > 256_000:
        raise ValueError(f"无法读取配置 {path.name}")
    data = json.loads(path.read_text("utf-8-sig"))
    if not isinstance(data, dict):
        raise ValueError(f"配置格式无效 {path.name}")
    return data


def validate_bundle(root, require_cli):
    manifest_path = root / MANIFEST
    manifest = read_json(manifest_path)
    official = manifest["official"]
    if (not isinstance(official, dict) or not isinstance(manifest.get("files"), dict)
            or manifest.get("distribution") != DIST or official.get("platform") != "windows-x64"
            or official.get("tag") != manifest.get("tag") or manifest.get("core_protocol") != 1
            or not re.fullmatch(r"photocraft-[0-9]+\.[0-9]+\.[0-9]+-windows-x64-portable", official.get("folder", ""))):
        raise ValueError("便捷包兼容性清单无效。")
    for name, expected in ((GUI, manifest["files"][GUI]), (CORE, manifest["files"][CORE]),
                           (CLI, official["cli_sha256"])):
        path = root / name
        if name == CLI and not require_cli and not os.path.lexists(path):
            continue
        if not path.is_file() or _is_link_or_reparse(path) or file_hash(path) != expected:
            raise ValueError(f"{name} 缺失或校验失败。请使用完整便捷包和对应的官方版本。")
    return manifest


def local_registration(root, manifest):
    shelf = os.environ.get("NATURAL_SHAPING_REGISTRY_DIR")
    if not shelf:
        base = os.environ.get("LOCALAPPDATA")
        if not base:
            raise ValueError("找不到当前账户的本机应用数据目录。")
        shelf = Path(base) / "NaturalShaping" / "PhotoCraft" / "bundles"
    shelf = Path(shelf)
    shelf.mkdir(parents=True, exist_ok=True)
    key = sha256(os.path.normcase(str(root)).encode("utf-8")).hexdigest()[:24]
    entry = shelf / f"{key}.json"
    data = {"schema": 1, "bundle": str(root), "tag": manifest["tag"],
            "manifest_sha256": file_hash(root / MANIFEST)}
    write_json_replace(entry, data)
    return entry


def write_json_replace(path, value, expected=None):
    if os.path.lexists(path) and (not path.is_file() or _is_link_or_reparse(path)):
        raise ValueError(f"无法写入 {path.name}")
    data = (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    with NamedTemporaryFile(dir=path.parent, prefix=".ns-", suffix=".tmp", delete=False) as out:
        temp = Path(out.name)
        try:
            out.write(data)
            out.close()
            if expected is not None and read_json(path) != expected:
                raise ValueError("设置刚被另一个窗口更新，请重新启动便捷包。")
            temp.replace(path)
        finally:
            out.close()
            temp.unlink(missing_ok=True)


def official_cli(source, official):
    if source.is_file() and source.suffix.lower() == ".zip":
        if file_hash(source) != official["zip_sha256"]:
            raise ValueError(f"官方 ZIP 校验未通过。需要 {official['tag']} Windows x64 便携版。")
        with ZipFile(source) as archive:
            # Official portable ZIPs have used both a version directory and the archive root.
            # The pinned archive bounds the contents and the installer checks the CLI hash.
            entries = archive.namelist()
            for name in (f"{official['folder']}/{CLI}", CLI):
                if name in entries:
                    return io.BytesIO(archive.read(name))
        raise ValueError("官方 ZIP 缺少 PhotoCraft 命令行程序。")
    if source.is_file() and source.name.lower() == GUI:
        source = source.parent
    elif source.is_dir() and not (source / GUI).is_file():
        source = source / official["folder"]
    if not source.is_dir() or not (source / GUI).is_file() or not (source / CLI).is_file():
        raise ValueError(f"请选择 {official['tag']} 官方 ZIP 或解压后的 PhotoCraft 目录。")
    if (file_hash(source / GUI) != official["gui_sha256"]
            or file_hash(source / CLI) != official["cli_sha256"]):
        raise ValueError(f"官方文件或版本校验未通过。需要 {official['tag']} Windows x64 便携版。")
    return (source / CLI).open("rb")


def install(root, source):
    meta = validate_bundle(root, require_cli=False)
    destination = root / CLI
    with official_cli(source, meta["official"]) as stream:
        if not destination.exists():
            with NamedTemporaryFile(dir=root, prefix=".cli-", suffix=".tmp", delete=False) as copy:
                temp = Path(copy.name)
                try:
                    shutil.copyfileobj(stream, copy)
                    copy.close()
                    if file_hash(temp) != meta["official"]["cli_sha256"]:
                        raise ValueError("官方 CLI 在读取期间发生变化。")
                    try:
                        if os.name == "nt":
                            temp.rename(destination)
                        else:
                            os.link(temp, destination)
                    except FileExistsError:
                        # A parallel setup may already have placed the same bytes.
                        pass
                finally:
                    copy.close()
                    temp.unlink(missing_ok=True)
    validate_bundle(root, require_cli=True)
    entry = local_registration(root, meta)
    return {"bundle": str(root), "tag": meta["tag"], "registration": str(entry)}


def managed_runtime(value, name, root, data_root):
    if not isinstance(value, str) or not value:
        return False
    path = Path(value)
    if path.name.lower() != name.lower() or not path.is_absolute():
        return False
    parent = path.parent.resolve()
    if parent == root:
        return True
    if parent.parent in {root.parent, data_root.parent} and MANAGED_DIRECTORY.fullmatch(parent.name):
        return True
    old = parent / MANIFEST
    if old.is_file():
        try:
            info = read_json(old)
        except (OSError, ValueError):
            return False
        if info.get("core_protocol") != 1:
            return False
        files = info.get("files")
        if isinstance(files, dict) and name in files:
            return True
        if name == CLI and info.get("distribution") == DIST:
            official = info.get("official")
            if isinstance(official, dict) and path.is_file() and not _is_link_or_reparse(path):
                try:
                    return file_hash(path) == official.get("cli_sha256")
                except OSError:
                    return False
    return False


def prepare_settings(root, data_root):
    data_root.mkdir(parents=True, exist_ok=True)
    config = data_root / "natural-shaping-settings.json"
    if os.path.lexists(config):
        original = read_json(config)
        updated = dict(original)
        if original.get("core_arguments", ["request"]) == ["request"] and managed_runtime(
            original.get("core_executable"), CORE, root, data_root
        ):
            updated.pop("core_executable")
        if managed_runtime(original.get("photocraft_cli"), CLI, root, data_root):
            updated.pop("photocraft_cli")
        if updated != original:
            write_json_replace(config, updated, expected=original)
    (data_root / "projects").mkdir(exist_ok=True)
    return config


def launch(root, data_root, args):
    validate_bundle(root, require_cli=True)
    config = prepare_settings(root, data_root)
    env = {**os.environ, "PHOTOCRAFT_CONFIG_DIR": str(data_root),
           "NATURAL_SHAPING_CONFIG": str(config), "NATURAL_SHAPING_MANAGED_BUNDLE": "1"}
    app = subprocess.Popen([str(root / GUI), "--new-instance", *args], cwd=root, env=env,
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return {"pid": app.pid, "data_root": str(data_root)}


def choose_source():
    class OpenFileName(ctypes.Structure):
        _fields_ = [
            ("size", wintypes.DWORD), ("owner", wintypes.HWND), ("instance", wintypes.HINSTANCE),
            ("filter", wintypes.LPCWSTR), ("custom_filter", wintypes.LPWSTR), ("custom_size", wintypes.DWORD),
            ("filter_index", wintypes.DWORD), ("file", wintypes.LPWSTR), ("file_size", wintypes.DWORD),
            ("title_file", wintypes.LPWSTR), ("title_size", wintypes.DWORD),
            ("directory", wintypes.LPCWSTR), ("title", wintypes.LPCWSTR), ("flags", wintypes.DWORD),
            ("file_offset", wintypes.WORD), ("extension", wintypes.WORD), ("def_ext", wintypes.LPCWSTR),
            ("custom_data", wintypes.LPARAM), ("hook", ctypes.c_void_p), ("template", wintypes.LPCWSTR),
            ("reserved", ctypes.c_void_p), ("reserved_dword", wintypes.DWORD), ("flags_ex", wintypes.DWORD),
        ]
    path = ctypes.create_unicode_buffer(32768)
    picker = OpenFileName()
    picker.size = ctypes.sizeof(picker)
    picker.filter = "PhotoCraft ZIP 或主程序\0*.zip;photocraft.exe\0\0"
    picker.file = ctypes.cast(path, wintypes.LPWSTR)
    picker.file_size = len(path)
    picker.title = "选择下载的 PhotoCraft 官方 ZIP 或解压后的 photocraft.exe"
    picker.flags = 0x80000 | 0x1000 | 0x800 | 0x8
    dialog = ctypes.windll.comdlg32
    if dialog.GetOpenFileNameW(ctypes.byref(picker)):
        return Path(path.value)
    if dialog.CommDlgExtendedError():
        raise OSError("无法打开 Windows 文件选择器。")
    return None


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    commands = parser.add_subparsers(dest="command", required=True)
    setup = commands.add_parser("install")
    setup.add_argument("official", type=Path, nargs="?")
    run = commands.add_parser("launch")
    run.add_argument("--data-root", type=Path)
    run.add_argument("args", nargs=argparse.REMAINDER)
    commands.add_parser("status")
    args = parser.parse_args(argv)
    try:
        root = args.bundle.resolve(strict=True)
        if args.command == "install":
            source = args.official or choose_source()
            if source is None:
                return 1
            result = install(root, source.resolve(strict=True))
        elif args.command == "launch":
            data = args.data_root or os.environ.get("NATURAL_SHAPING_DATA_DIR") or root.parent / "natural-shaping-user-data"
            items = args.args[1:] if args.args[:1] == ["--"] else args.args
            result = launch(root, Path(data).resolve(), items)
        else:
            meta = validate_bundle(root, require_cli=True)
            result = {"bundle": str(root), "tag": meta["tag"], "version": meta["module_version"],
                      "core": str(root / CORE), "cli": str(root / CLI)}
        print(json.dumps(result, ensure_ascii=False))
        return 0
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(str(error), file=sys.stderr)
        return 2
