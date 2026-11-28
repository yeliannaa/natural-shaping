"""Isolated PhotoCraft CLI boundary for verified layered 8-bit delivery.

The core and UI need not know PhotoCraft commands. No desktop document is opened
or changed: one owned, capability-scoped `serve` process operates on input copies.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import queue
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any, Sequence

from PIL import Image


class AdapterError(RuntimeError):
    """An adapter operation failed without publishing an output bundle."""


class AdapterTimeout(AdapterError):
    pass


class AdapterCancelled(AdapterError):
    pass


# PhotoCraft v0.23.1 writes its built-in sRGB ICC to flattened PNGs from untagged documents.
_PHOTOCRAFT_DEFAULT_SRGB = "17127858886f0b0feef23989b1b78a6c3ec6e423bac03ab4aca9ba38992714d9"
_PSD_ICC_RESOURCE = 1039


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def _png8(path: Path, *, patch: bool = False) -> Image.Image:
    with path.open("rb") as handle:
        header = handle.read(33)
    if len(header) != 33 or header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR":
        raise AdapterError("Layered export requires normalized 8-bit RGB/RGBA PNG inputs")
    width, height, depth, color = struct.unpack(">IIBB", header[16:26])
    if depth != 8 or color not in (2, 6):
        raise AdapterError("Layered export supports 8-bit RGB/RGBA PNG only; no implicit depth conversion")
    if patch and color != 6:
        raise AdapterError("The full-canvas patch must be an RGBA PNG with its effective mask in alpha")
    with Image.open(path) as source:
        if source.size != (width, height):
            raise AdapterError("Invalid PNG dimensions")
        source.load()
        result = source.convert("RGBA")
    if not patch and result.getchannel("A").getextrema() != (255, 255):
        raise AdapterError("Phase-one layered export requires an opaque photo master")
    return result


class _ServeProcess:
    """A serialized, bounded JSON-lines transport; edits are never retried."""

    def __init__(self, command: Sequence[str], root: Path, timeout: float,
                 cancel_event: threading.Event | None = None):
        if not 0 < timeout <= 600:
            raise AdapterError("timeout must be greater than zero and at most 600 seconds")
        self.timeout, self.cancel_event = timeout, cancel_event
        self.sequence, self.closed = 0, False
        self._replies: queue.Queue[Any] = queue.Queue()
        self._stderr = (root / "stderr.log").open("wb")
        self._log = (root / "rpc.jsonl").open("w", encoding="utf-8")
        env = os.environ.copy()
        env["PHOTOCRAFT_CONFIG_DIR"] = str(root / "config")
        try:
            self.process = subprocess.Popen(
                list(command) + ["serve", "--automation-read-root", str(root),
                                 "--automation-write-root", str(root)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self._stderr,
                cwd=root, env=env, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
        except Exception:
            self._stderr.close()
            self._log.close()
            raise

        def consume() -> None:
            try:
                assert self.process.stdout is not None
                while True:
                    line = self.process.stdout.readline(8 * 1024 * 1024 + 1)
                    if not line:
                        self._replies.put(None)
                        return
                    if len(line) > 8 * 1024 * 1024 or not line.endswith(b"\n"):
                        self._replies.put(AdapterError("PhotoCraft reply exceeded its JSON-line limit"))
                        return
                    self._replies.put(line)
            except Exception as error:
                self._replies.put(error)

        self._reader = threading.Thread(target=consume, daemon=True)
        self._reader.start()

    def call(self, method: str, params: dict[str, Any] | None = None) -> Any:
        if self.closed:
            raise AdapterError("The owned PhotoCraft process has already been closed")
        self._check_cancel()
        self.sequence += 1
        request = {"id": self.sequence, "method": method, "params": params or {}}
        started = time.monotonic()
        try:
            assert self.process.stdin is not None
            self.process.stdin.write((json.dumps(request, ensure_ascii=False) + "\n").encode("utf-8"))
            self.process.stdin.flush()
            while True:
                self._check_cancel()
                remaining = self.timeout - (time.monotonic() - started)
                if remaining <= 0:
                    raise AdapterTimeout(f"PhotoCraft {method} exceeded {self.timeout:g} seconds")
                try:
                    line = self._replies.get(timeout=min(remaining, 0.05))
                    break
                except queue.Empty:
                    continue
            if line is None:
                raise AdapterError(f"PhotoCraft exited before replying to {method}")
            if isinstance(line, Exception):
                raise AdapterError(str(line))
            response = json.loads(line)
            if response.get("id") != self.sequence:
                raise AdapterError("PhotoCraft returned an unexpected reply id; request was not retried")
            self._log.write(json.dumps({"request": request, "response": response,
                                        "elapsed_seconds": time.monotonic() - started}, ensure_ascii=False) + "\n")
            self._log.flush()
            if response.get("ok") is not True:
                raise AdapterError(f"PhotoCraft {method}: {response.get('error', 'unknown error')}")
            return response.get("result")
        except (OSError, ValueError) as error:
            raise AdapterError(f"PhotoCraft transport failed: {error}") from error

    def _check_cancel(self) -> None:
        if self.cancel_event is not None and self.cancel_event.is_set():
            raise AdapterCancelled("Layered export cancelled")

    def close(self) -> None:
        if self.closed:
            return
        self.closed = True
        if self.process.stdin is not None:
            try:
                self.process.stdin.close()
            except OSError:
                pass
        try:
            self.process.wait(timeout=1)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        self._reader.join(timeout=1)
        if self.process.stdout is not None:
            self.process.stdout.close()
        self._stderr.close()
        self._log.close()

    def __enter__(self) -> "_ServeProcess":
        return self

    def __exit__(self, *_args: Any) -> None:
        self.close()


def _flatten(layers: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return [child for layer in layers for child in [layer, *_flatten(layer.get("children", []))]]


def _remove_generated_png_icc(path: Path) -> None:
    """Keep all other PNG bytes, including compressed pixels and DPI."""
    temporary = path.with_suffix(".untagged.png")
    with path.open("rb") as source:
        source.seek(8)
        while True:
            start = source.tell()
            header = source.read(8)
            if len(header) != 8:
                raise AdapterError("Cannot restore the untagged PNG")
            size, kind = struct.unpack(">I4s", header)
            if kind in (b"IDAT", b"IEND"):
                raise AdapterError("Cannot locate the generated ICC before PNG image data")
            source.seek(size + 4, os.SEEK_CUR)
            if kind == b"iCCP":
                end = source.tell()
                source.seek(0)
                with temporary.open("xb") as target:
                    target.write(source.read(start))
                    source.seek(end)
                    shutil.copyfileobj(source, target)
                break
    temporary.replace(path)


def _validate_export(stage: Path, base: Image.Image, patch: Image.Image | None,
                     initial: dict[str, Any], reopened: dict[str, Any]) -> dict[str, Any]:
    expected_size = base.size
    expected_layers = 2 if patch is not None else 1
    for state in (initial, reopened):
        if (state.get("width"), state.get("height")) != expected_size or state.get("depth") != 8:
            raise AdapterError("PhotoCraft output dimensions or bit depth differ from the normalized master")
        if len(_flatten(state.get("layers", []))) != expected_layers:
            raise AdapterError("PhotoCraft layered PSD did not retain the expected base and patch layers")
    with Image.open(stage / "result.png") as image:
        actual = image.convert("RGBA")
    with Image.open(stage / "reopened.png") as image:
        roundtrip = image.convert("RGBA")
    if actual.size != expected_size or roundtrip.size != expected_size:
        raise AdapterError("The full-resolution PNG or reopened PSD has an incorrect canvas")
    profile = base.info.get("icc_profile")
    actual_profile = actual.info.get("icc_profile")
    roundtrip_profile = roundtrip.info.get("icc_profile")
    if actual_profile != profile or roundtrip_profile != profile:
        if profile is not None or any(
            item is not None and hashlib.sha256(item).hexdigest() != _PHOTOCRAFT_DEFAULT_SRGB
            for item in (actual_profile, roundtrip_profile)
        ):
            raise AdapterError("PNG or reopened PSD changed the master ICC profile")
        with Image.open(stage / "result.psd") as psd:
            if any(key == _PSD_ICC_RESOURCE for key, _, _ in psd.resources):
                raise AdapterError("The layered PSD embedded a profile in an untagged master")
    expected = Image.alpha_composite(base, patch) if patch is not None else base
    # Avoid adding numpy as an adapter dependency. Per-channel extrema do not hide
    # an isolated bad pixel, and zero-alpha protection is audited separately.
    from PIL import ImageChops
    composite_error = max(high for _, high in ImageChops.difference(actual, expected).getextrema())
    roundtrip_error = max(high for _, high in ImageChops.difference(actual, roundtrip).getextrema())
    if composite_error > 1 or roundtrip_error > 1:
        raise AdapterError(f"Layered delivery pixel audit failed (composite={composite_error}, PSD reopen={roundtrip_error})")
    protected_error = 0
    if patch is not None:
        protected = patch.getchannel("A").point(lambda alpha: 255 if alpha == 0 else 0)
        protected_diff = Image.composite(ImageChops.difference(actual, base),
                                          Image.new("RGBA", base.size), protected)
        protected_error = max(high for _, high in protected_diff.getextrema())
        if protected_error:
            raise AdapterError("Layered export changed pixels outside the effective patch alpha")
    if profile is None and actual_profile is not None:
        _remove_generated_png_icc(stage / "result.png")
    return {"composite_max_rgba8": composite_error,
            "psd_reopen_max_rgba8": roundtrip_error,
            "protected_max_rgba8": protected_error,
            "layer_count": expected_layers, "psd_reopened": True,
            "icc_profile_preserved": True}


def export_layered(cli: str | os.PathLike[str], base_png: str | os.PathLike[str],
                   output_dir: str | os.PathLike[str], *,
                   patch_png: str | os.PathLike[str] | None = None,
                   patch_name: str = "局部修复", timeout: float = 60,
                   cancel_event: threading.Event | None = None) -> dict[str, Any]:
    """Publish a new verified PSD/PNG bundle, or leave no delivery directory.

    Inputs: normalized opaque RGB/RGBA8 master and optional same-size RGBA8 patch.
    Patch alpha must already contain the effective mask; placement is 1:1 at [0,0].
    `output_dir` must not exist. A successful same-parent rename commits both files
    together. Timeout/cancellation terminates only the child created by this call.
    """
    cli_path = Path(cli).expanduser().resolve(strict=True)
    base_path = Path(base_png).expanduser().resolve(strict=True)
    patch_path = Path(patch_png).expanduser().resolve(strict=True) if patch_png is not None else None
    target = Path(output_dir).expanduser().absolute()
    if target.exists() or target.is_symlink():
        raise AdapterError("Output bundle already exists; choose a new version directory")
    if not cli_path.is_file() or not base_path.is_file() or (patch_path and not patch_path.is_file()):
        raise AdapterError("CLI and image inputs must be regular files")
    if not isinstance(patch_name, str) or not patch_name.strip() or len(patch_name) > 200:
        raise AdapterError("patch_name must contain 1–200 characters")
    if not 0 < timeout <= 600:
        raise AdapterError("timeout must be greater than zero and at most 600 seconds")
    if cancel_event is not None and cancel_event.is_set():
        raise AdapterCancelled("Layered export cancelled before starting")
    target.parent.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix=".natural-shaping-export-", dir=target.parent))
    committed = False
    started = time.monotonic()
    try:
        shutil.copyfile(base_path, stage / "base.png")
        base = _png8(stage / "base.png")
        patch = None
        if patch_path is not None:
            shutil.copyfile(patch_path, stage / "patch.png")
            patch = _png8(stage / "patch.png", patch=True)
            if patch.size != base.size:
                raise AdapterError("Patch and master must have identical full-canvas dimensions")
            if patch.info.get("icc_profile") != base.info.get("icc_profile"):
                raise AdapterError("Patch and master must use the same ICC profile; convert in the core before export")
        with _ServeProcess([str(cli_path)], stage, timeout, cancel_event) as process:
            process.call("doc.open", {"path": "base.png"})
            state = process.call("doc.inspect")
            if len(state.get("layers", [])) != 1:
                raise AdapterError("Normalized raster master should create exactly one base layer")
            process.call("engine.execute", {"command": "layer.setProps",
                         "params": {"layer": state["layers"][0]["id"], "name": "稳定母版"}})
            if patch is not None:
                placed = process.call("doc.place", {"path": "patch.png", "fit": False,
                            "scale": 100, "center": [base.width / 2, base.height / 2]})
                process.call("engine.execute", {"command": "layer.setProps",
                             "params": {"layer": placed["layer"], "name": patch_name,
                                        "opacity": 1, "blend": "Normal"}})
            initial = process.call("doc.inspect")
            process.call("doc.save", {"path": "result.psd"})
            # doc.render is a capped preview in headless automation. doc.save PNG
            # is the actual full-resolution export, including canvases >2048px.
            process.call("doc.save", {"path": "result.png"})
            process.call("doc.open", {"path": "result.psd"})
            reopened = process.call("doc.inspect")
            process.call("doc.save", {"path": "reopened.png"})
        audit = _validate_export(stage, base, patch, initial, reopened)
        if cancel_event is not None and cancel_event.is_set():
            raise AdapterCancelled("Layered export cancelled before delivery")
        metadata = {"schema": "natural-shaping.photocraft-export/v1", "adapter": "photocraft-cli",
                    "width": base.width, "height": base.height, "depth": 8,
                    "base_sha256": _sha256(stage / "base.png"),
                    "patch_sha256": _sha256(stage / "patch.png") if patch is not None else None,
                    "cli_sha256": _sha256(cli_path), "layers": reopened["layers"],
                    "validation": audit, "elapsed_seconds": round(time.monotonic() - started, 3),
                    "files": {"psd": {"name": "result.psd", "sha256": _sha256(stage / "result.psd")},
                              "png": {"name": "result.png", "sha256": _sha256(stage / "result.png")}}}
        (stage / "adapter.json").write_text(json.dumps(metadata, ensure_ascii=False, indent=2), encoding="utf-8")
        # Temporary source copies and logs stay private to this call, not in a
        # user-facing delivery bundle. The project owns its original asset store.
        for name in ("base.png", "patch.png", "reopened.png", "rpc.jsonl", "stderr.log"):
            (stage / name).unlink(missing_ok=True)
        if (stage / "config").exists():
            shutil.rmtree(stage / "config")
        if target.exists() or target.is_symlink():
            raise AdapterError("Output bundle appeared during export; refusing to replace it")
        stage.rename(target)
        committed = True
        return {**metadata, "output_dir": str(target.resolve()),
                "psd_path": str((target / "result.psd").resolve()),
                "png_path": str((target / "result.png").resolve())}
    except AdapterError:
        raise
    except Exception as error:
        raise AdapterError(str(error)) from error
    finally:
        if not committed and stage.exists():
            shutil.rmtree(stage)


def export_project(project: Any, version_id: str | None, destination: str | os.PathLike[str],
                   cli: str | os.PathLike[str], require_accepted: bool = True, *,
                   timeout: float = 60,
                   cancel_event: threading.Event | None = None) -> dict[str, Any]:
    """Deliver one verified core version as an accepted final or named candidate.

    `project` may be a Project instance or its directory. Core schema/review
    validation stays in Project.version_snapshot; the adapter never edits it.
    """
    if not isinstance(require_accepted, bool):
        raise AdapterError("require_accepted must be true or false")
    if isinstance(project, (str, os.PathLike)):
        from natural_shaping.project import Project
        project = Project(project)
    snapshot = project.version_snapshot(version_id, require_accepted=require_accepted)
    version_id = snapshot["id"]
    target = Path(destination).expanduser().resolve()
    root = Path(project.root).resolve()
    if target.exists() or target.is_symlink():
        raise AdapterError("Output bundle already exists; choose a new version directory")
    if target == root or root.is_relative_to(target):
        raise AdapterError("Export destination cannot contain the project directory")
    if target.is_relative_to(root) and not target.is_relative_to(root / "exports"):
        raise AdapterError("Exports inside a project must be under its exports directory")
    target.parent.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix=".natural-shaping-project-export-", dir=target.parent))
    bundle = stage / "bundle"
    try:
        patch_path = snapshot.get("patch_image_path")
        base_path = snapshot["base_image_path"] if patch_path else snapshot["image_path"]
        result = export_layered(cli, base_path, bundle, patch_png=patch_path,
                                patch_name=(snapshot.get("note") or "局部修复")[:200], timeout=timeout,
                                cancel_event=cancel_event)
        # The project version is authoritative, not merely a plausible render of
        # two inputs. Audit the actual saved version before publishing a bundle.
        from PIL import ImageChops
        authoritative = _png8(Path(snapshot["image_path"]))
        delivered = _png8(bundle / "result.png")
        if delivered.size != authoritative.size:
            raise AdapterError("PSD delivery does not match the selected project's canvas")
        max_error = max(high for _, high in ImageChops.difference(delivered, authoritative).getextrema())
        if max_error > 1:
            raise AdapterError("PSD delivery differs from the selected project version")
        # Recheck exact-version integrity and acceptance after potentially lengthy
        # rendering; a revoked acceptance is not silently retained in delivery.
        final_snapshot = project.version_snapshot(version_id, require_accepted=require_accepted)
        if final_snapshot["image"]["sha256"] != snapshot["image"]["sha256"]:
            raise AdapterError("Selected version changed during layered export")
        manifest = {"schema_version": 1, "format": "PSD", "version_id": version_id,
                    "project_id": final_snapshot.get("project_id"),
                    "source_sha256": final_snapshot.get("source_sha256"),
                    "master_sha256": final_snapshot["image"]["sha256"],
                    "delivery_state": "accepted_final" if require_accepted else "candidate",
                    "width": result["width"], "height": result["height"], "bit_depth": 8,
                    "reviews": final_snapshot["reviews"], "risks": final_snapshot["risks"],
                    "training_authorization_inherited": False,
                    "version_max_rgba8": max_error, "files": result["files"]}
        (bundle / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
        if cancel_event is not None and cancel_event.is_set():
            raise AdapterCancelled("Layered export cancelled before delivery")
        if target.exists() or target.is_symlink():
            raise AdapterError("Output bundle appeared during export; refusing to replace it")
        bundle.rename(target)
        return {"directory": str(target), "path": str(target / "result.psd"),
                "psd_path": str(target / "result.psd"), "png_path": str(target / "result.png"),
                "manifest_path": str(target / "manifest.json"), "manifest": manifest,
                "validation": result["validation"]}
    finally:
        if stage.exists():
            shutil.rmtree(stage)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--request", required=True, type=Path,
                        help="UTF-8 JSON containing operation=export_layered and export arguments")
    arguments = parser.parse_args(argv)
    try:
        request = json.loads(arguments.request.read_text(encoding="utf-8-sig"))
        if not isinstance(request, dict):
            raise AdapterError("Expected a JSON request object")
        operation = request.pop("operation", None)
        functions = {"export_layered": (export_layered, {"cli", "base_png", "output_dir", "patch_png", "patch_name", "timeout"}),
                     "export_project": (export_project, {"project", "version_id", "destination", "cli", "require_accepted", "timeout"})}
        if operation not in functions:
            raise AdapterError("Supported operations are export_layered and export_project")
        function, allowed = functions[operation]
        if set(request) - allowed:
            raise AdapterError("Unknown export request fields")
        result = function(**request)
        print(json.dumps({"ok": True, "result": result}, ensure_ascii=False))
        return 0
    except Exception as error:
        print(json.dumps({"ok": False, "error": str(error), "type": type(error).__name__}, ensure_ascii=False))
        return 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
