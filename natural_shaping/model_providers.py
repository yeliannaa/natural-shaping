"""Small, independent generation providers; no SDK, GPU runtime or model imports.

Profiles are non-secret snapshots. Only run_provider starts inference or makes a
paid request; probe_provider performs local validation only.
"""
from __future__ import annotations

import base64
import binascii
import copy
import ctypes
import hashlib
import http.client
import ipaddress
import json
import math
import os
from pathlib import Path
import queue
import re
import shutil
import socket
import subprocess
import tempfile
import threading
import time
from urllib.parse import urlsplit
import uuid

from PIL import Image

from .errors import WorkflowError


MAX_INPUT_BYTES = 32 * 1024 * 1024
MAX_RESPONSE_BYTES = 96 * 1024 * 1024
MAX_OUTPUT_BYTES = 64 * 1024 * 1024
MAX_PIXELS = 64_000_000
_COMMON = {"id", "kind", "label", "enabled"}
_FIELDS = {
    "qwen_ncnn": _COMMON | {"executable", "model_dir", "gpu", "steps", "cfg", "seed",
                              "timeout_seconds", "lora_path", "lora_scale"},
    "openai_images": _COMMON | {"base_url", "model", "api_key_env", "size", "quality", "timeout_seconds"},
    "codex_bridge": _COMMON,
}


def reference_capability(profile, references=None, *, required=False):
    """Only advertise routes whose actual image transport is implemented here."""
    references = references or []
    kind = profile.get("kind", profile.get("type"))
    parsed = urlsplit(profile.get("base_url", ""))
    known_models = {"gpt-image-1", "gpt-image-1-mini", "gpt-image-1.5", "gpt-image-2"}
    supported = kind == "codex_bridge" or (kind == "openai_images"
        and parsed.scheme == "https" and parsed.hostname == "api.openai.com"
        and parsed.path.rstrip("/") == "/v1" and profile.get("model") in known_models)
    result = {"supported": supported, "maximum_references": 3 if supported else 0,
              "transport": "ordered_image_inputs" if supported else "single_image_only_or_unknown"}
    if required and references:
        if not supported:
            raise _error("aesthetic_reference_backend_unsupported", "This route does not have verified multiple-image reference input. Choose a supported route or prepare explicitly without image references.")
        if not isinstance(references, list) or len(references) > 3:
            raise _error("invalid_aesthetic_reference", "At most three image references may be supplied.")
        if any(item.get("scope") != "cloud_allowed" for item in references):
            raise _error("aesthetic_reference_transfer_required", "Selected image references have local-only scope. Explicit cloud image transfer permission is required for this route.")
    return result


def reference_inputs(task):
    """Read only bounded, hash-bound task copies; never follow profile paths."""
    references = task.get("reference_images", [])
    if not isinstance(references, list) or len(references) > 3:
        raise _error("invalid_aesthetic_reference", "The task image reference list exceeds its bound.")
    from .aesthetic_context import reference_selections
    if references:
        reference_selections([{key: item.get(key) for key in ("id", "targets", "identity", "scope")} if isinstance(item, dict) else item for item in references])
    result, seen = [], set()
    task_directory = Path(task["input_path"]).resolve().parent
    for index, item in enumerate(references):
        if not isinstance(item, dict) or not isinstance(item.get("id"), str) or item.get("id") in seen:
            raise _error("invalid_aesthetic_reference", "Reference inputs must have unique identifiers.")
        seen.add(item.get("id"))
        if not isinstance(item.get("image"), dict):
            raise _error("invalid_aesthetic_reference", "Reference image hash metadata is missing.")
        expected = task_directory / ("reference-" + str(index + 1) + ".png")
        if str(expected) != item.get("image_path") or not expected.is_file() or not 0 < expected.stat().st_size <= 8 * 1024 * 1024:
            raise _error("aesthetic_reference_scope", "Reference input is outside its immutable task copy or exceeds its bound.")
        data = expected.read_bytes()
        if hashlib.sha256(data).hexdigest() != item.get("image", {}).get("sha256"):
            raise _error("aesthetic_reference_changed", "Reference input pixels no longer match the prepared task.")
        from io import BytesIO
        try:
            with Image.open(BytesIO(data)) as image:
                if max(image.size) > 1024 or getattr(image, "n_frames", 1) != 1:
                    raise ValueError()
                image.load()
        except Exception:
            raise _error("invalid_aesthetic_reference", "Reference input must be a single bounded raster image.")
        result.append(data)
    return result


def _error(code, message):
    return WorkflowError(code, message)


def default_config():
    return {"schema_version": 1, "default_local": "local-qwen", "default_cloud": "codex-image",
            "providers": [
                {"id": "local-qwen", "kind": "qwen_ncnn", "label": "本地 Qwen", "enabled": True,
                 "executable": "", "model_dir": "", "gpu": 0, "steps": 40, "cfg": 1,
                 "seed": 4218, "timeout_seconds": 1800, "lora_path": "", "lora_scale": 1},
                {"id": "cloud-image", "kind": "openai_images", "label": "云端 Image API", "enabled": False,
                 "base_url": "https://api.openai.com/v1", "model": "", "api_key_env": "OPENAI_API_KEY",
                 "size": "auto", "quality": "high", "timeout_seconds": 600},
                {"id": "codex-image", "kind": "codex_bridge", "label": "Codex 内置 Image", "enabled": True},
            ]}


def _text(value, name, maximum=4096, allow_empty=False):
    if not isinstance(value, str) or len(value) > maximum or any(c in value for c in ("\0", "\r", "\n")):
        raise _error("invalid_model_config", "Invalid " + name + ".")
    if not allow_empty and not value.strip():
        raise _error("invalid_model_config", name + " must not be empty.")
    if value.strip().startswith("sk-") and len(value.strip()) >= 20:
        raise _error("invalid_model_config", "Do not paste an API key into provider configuration; use an environment variable name.")
    return value


def _integer(value, name, low, high):
    if isinstance(value, bool) or not isinstance(value, int) or not low <= value <= high:
        raise _error("invalid_model_config", name + " must be an integer in the supported range.")
    return value


def _number(value, name, low, high):
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value) or not low <= value <= high:
        raise _error("invalid_model_config", name + " must be a finite number in the supported range.")
    return value


def _endpoint(value):
    value = _text(value, "base_url", 2048).rstrip("/")
    try:
        parsed = urlsplit(value)
        if not parsed.hostname or parsed.username or parsed.password or parsed.query or parsed.fragment:
            raise ValueError()
        if parsed.port is not None and not 1 <= parsed.port <= 65535:
            raise ValueError()
        if parsed.scheme != "https":
            host = parsed.hostname.lower()
            loopback = host == "localhost"
            try:
                loopback = loopback or ipaddress.ip_address(host).is_loopback
            except ValueError:
                pass
            if parsed.scheme != "http" or not loopback:
                raise ValueError()
    except (ValueError, TypeError):
        raise _error("invalid_model_config", "Use an HTTPS API endpoint without credentials/query, or HTTP loopback for local testing.")
    return value


def _profile(profile):
    if not isinstance(profile, dict) or not isinstance(profile.get("kind"), str) or profile["kind"] not in _FIELDS:
        raise _error("invalid_model_config", "Unknown provider type.")
    kind = profile["kind"]
    if set(profile) - _FIELDS[kind]:
        # Never echo an unknown field or its value: this can be a pasted key.
        raise _error("invalid_model_config", "Unknown provider fields; store only the API key environment variable name.")
    defaults = next(p for p in default_config()["providers"] if p["kind"] == kind)
    result = {**defaults, **copy.deepcopy(profile)}
    ident = _text(result["id"], "provider id", 80)
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,79}", ident):
        raise _error("invalid_model_config", "Invalid provider id.")
    _text(result["label"], "provider label", 200)
    if not isinstance(result["enabled"], bool):
        raise _error("invalid_model_config", "enabled must be true or false.")
    if kind == "qwen_ncnn":
        for field in ("executable", "model_dir", "lora_path"):
            _text(result[field], field, allow_empty=True)
        _integer(result["gpu"], "gpu", -1, 16)
        _integer(result["steps"], "steps", 1, 200)
        _number(result["cfg"], "cfg", 0, 50)
        _integer(result["seed"], "seed", -1, 2**31 - 1)
        _number(result["lora_scale"], "lora_scale", -4, 4)
        _integer(result["timeout_seconds"], "timeout_seconds", 1, 86400)
    elif kind == "openai_images":
        result["base_url"] = _endpoint(result["base_url"])
        _text(result["model"], "model", 200, allow_empty=True)
        name = _text(result["api_key_env"], "api_key_env", 128)
        if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,127}", name):
            raise _error("invalid_model_config", "api_key_env must be an environment variable name, never an API key.")
        size = _text(result["size"], "size", 32)
        if size != "auto":
            match = re.fullmatch(r"([1-9][0-9]{0,3})x([1-9][0-9]{0,3})", size)
            if not match:
                raise _error("invalid_model_config", "size must be auto or WIDTHxHEIGHT.")
            width, height = map(int, match.groups())
            if width % 16 or height % 16 or max(width, height) > 8192 or not 1 / 3 <= width / height <= 3:
                raise _error("invalid_model_config", "Cloud size edges must be multiples of 16 and aspect ratio between 1:3 and 3:1.")
        if result["quality"] not in ("auto", "low", "medium", "high"):
            raise _error("invalid_model_config", "Unsupported image quality.")
        _integer(result["timeout_seconds"], "timeout_seconds", 1, 3600)
    return result


def validate_config(config):
    if not isinstance(config, dict) or set(config) != {"schema_version", "providers", "default_local", "default_cloud"}:
        raise _error("invalid_model_config", "Invalid model configuration fields.")
    if type(config["schema_version"]) is not int or config["schema_version"] != 1:
        raise _error("invalid_model_config", "Unsupported model configuration schema.")
    providers = config["providers"]
    if not isinstance(providers, list) or not 1 <= len(providers) <= 20:
        raise _error("invalid_model_config", "providers must contain between 1 and 20 profiles.")
    profiles = [_profile(p) for p in providers]
    identifiers = [p["id"] for p in profiles]
    if len(identifiers) != len(set(identifiers)):
        raise _error("invalid_model_config", "Provider identifiers must be unique.")
    for field, allowed_types in (("default_local", {"qwen_ncnn"}), ("default_cloud", {"openai_images", "codex_bridge"})):
        ident = _text(config[field], field, 80)
        if not any(p["id"] == ident and p["kind"] in allowed_types for p in profiles):
            raise _error("invalid_model_config", "Default provider is missing or belongs to the wrong lane.")
    return {"schema_version": 1, "providers": profiles,
            "default_local": config["default_local"], "default_cloud": config["default_cloud"]}


_QWEN_REQUIRED = (
    "processor/merges.txt", "processor/vocab.txt",
    "text_encoder/text_encoder.ncnn.param", "text_encoder/text_encoder.ncnn.bin",
    "transformer/blocks.ncnn.param", "transformer/blocks.ncnn.bin",
    "transformer/input.ncnn.param", "transformer/input.ncnn.bin",
    "transformer/output.ncnn.param", "transformer/output.ncnn.bin",
    "vae/encoder.ncnn.param", "vae/encoder.ncnn.bin",
    "vae/decoder.ncnn.param", "vae/decoder.ncnn.bin",
    "vision/vision_encoder.ncnn.param", "vision/vision_encoder.ncnn.bin", "vision/vision_pos_embed.f32",
)


def probe_provider(profile):
    profile = _profile(profile)
    result = {"provider_id": profile["id"], "kind": profile["kind"], "ready": False,
              "model_loaded": False, "network_request_made": False}
    if not profile["enabled"]:
        return {**result, "reason": "provider_disabled"}
    if profile["kind"] == "codex_bridge":
        return {**result, "ready": True, "requires_external": True, "reason": "external_claim_required"}
    if profile["kind"] == "qwen_ncnn":
        executable, model = profile["executable"], profile["model_dir"]
        if not executable or not model:
            return {**result, "reason": "local_paths_not_configured"}
        if not Path(executable).is_file():
            return {**result, "reason": "executable_missing"}
        missing = [name for name in _QWEN_REQUIRED if not (Path(model) / name).is_file()]
        if not (Path(model) / "vision").is_dir():
            missing.append("vision/")
        if missing:
            return {**result, "reason": "model_files_missing", "missing_files": missing}
        if profile["lora_path"] and not Path(profile["lora_path"]).is_file():
            return {**result, "reason": "lora_missing"}
        return {**result, "ready": True, "reason": "local_files_present"}
    name = profile["api_key_env"]
    credential = os.environ.get(name)
    present = bool(credential and credential.strip() and "\r" not in credential and "\n" not in credential)
    return {**result, "ready": bool(profile["model"].strip() and present),
            "credential_present": present,
            "reason": "configured_not_network_verified" if profile["model"].strip() and present else "model_or_environment_key_missing"}


def _emit(callback, **fields):
    if isinstance(fields.get("progress"), (int, float)) and not isinstance(fields["progress"], bool):
        fields["fraction"] = max(0, min(1, fields["progress"]))
        fields["percent"] = fields["fraction"] * 100
    if callback:
        try:
            callback(fields)
        except Exception:
            raise _error("provider_progress_failed", "Could not record generation progress.")


def _cancelled(event):
    if event is not None and event.is_set():
        raise _error("generation_cancelled", "Generation was cancelled.")


def _task_input(task):
    if not isinstance(task, dict):
        raise _error("invalid_generation_task", "Generation task must be an object.")
    prompt = task.get("prompt")
    if not isinstance(prompt, str) or not prompt.strip() or len(prompt) > 32000 or "\0" in prompt:
        raise _error("invalid_generation_task", "A non-empty prompt of at most 32000 characters is required.")
    dimensions = task.get("target_size")
    if not isinstance(dimensions, (list, tuple)) or len(dimensions) != 2 or any(
        isinstance(x, bool) or not isinstance(x, int) or not 1 <= x <= 8192 for x in dimensions
    ) or dimensions[0] * dimensions[1] > MAX_PIXELS:
        raise _error("invalid_generation_task", "Invalid generation target_size.")
    raw_path = task.get("input_path")
    if not isinstance(raw_path, str) or not raw_path:
        raise _error("invalid_generation_task", "Task input path is required.")
    path = Path(raw_path).resolve()
    try:
        if not path.is_file() or not 0 < path.stat().st_size <= MAX_INPUT_BYTES:
            raise _error("generation_input_limit", "Generation input is missing or exceeds 32 MiB.")
        data = path.read_bytes()
        expected_hash = task.get("input_sha256")
        if not isinstance(expected_hash, str) or hashlib.sha256(data).hexdigest() != expected_hash:
            raise _error("generation_input_changed", "Generation input hash does not match the prepared task.")
        from io import BytesIO
        with Image.open(BytesIO(data)) as original:
            if original.size != tuple(dimensions) or original.width * original.height > MAX_PIXELS:
                raise _error("generation_input_geometry", "Input dimensions differ from the prepared target.")
            original.load()
            image = original.convert("RGBA")
            image.info = dict(original.info)
    except WorkflowError:
        raise
    except Exception:
        raise _error("generation_input_invalid", "Prepared generation input could not be decoded.")
    return path, data, image, tuple(dimensions), prompt


def _edge_pad(image, multiple):
    width = ((image.width + multiple - 1) // multiple) * multiple
    height = ((image.height + multiple - 1) // multiple) * multiple
    left, top = (width - image.width) // 2, (height - image.height) // 2
    right, bottom = width - image.width - left, height - image.height - top
    source = image.convert("RGB")
    padded = Image.new("RGB", (width, height))
    padded.paste(source, (left, top))
    if left:
        padded.paste(source.crop((0, 0, 1, source.height)).resize((left, source.height), Image.Resampling.NEAREST), (0, top))
    if right:
        padded.paste(source.crop((source.width - 1, 0, source.width, source.height)).resize((right, source.height), Image.Resampling.NEAREST), (left + source.width, top))
    if top:
        padded.paste(padded.crop((0, top, width, top + 1)).resize((width, top), Image.Resampling.NEAREST), (0, 0))
    if bottom:
        padded.paste(padded.crop((0, top + source.height - 1, width, top + source.height)).resize((width, bottom), Image.Resampling.NEAREST), (0, top + source.height))
    return padded, [left, top, right, bottom]


class _OwnedWindowsJob:
    """Kill only the process tree assigned by this provider when its worker dies."""
    def __init__(self, process):
        self.handle = None
        if os.name != "nt":
            return
        from ctypes import wintypes
        class Basic(ctypes.Structure):
            _fields_ = [("PerProcessUserTimeLimit", ctypes.c_int64), ("PerJobUserTimeLimit", ctypes.c_int64),
                        ("LimitFlags", wintypes.DWORD), ("MinimumWorkingSetSize", ctypes.c_size_t),
                        ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", wintypes.DWORD),
                        ("Affinity", ctypes.c_size_t), ("PriorityClass", wintypes.DWORD),
                        ("SchedulingClass", wintypes.DWORD)]
        class Io(ctypes.Structure):
            _fields_ = [(name, ctypes.c_uint64) for name in ("ReadOperationCount", "WriteOperationCount", "OtherOperationCount", "ReadTransferCount", "WriteTransferCount", "OtherTransferCount")]
        class Extended(ctypes.Structure):
            _fields_ = [("BasicLimitInformation", Basic), ("IoInfo", Io),
                        ("ProcessMemoryLimit", ctypes.c_size_t), ("JobMemoryLimit", ctypes.c_size_t),
                        ("PeakProcessMemoryUsed", ctypes.c_size_t), ("PeakJobMemoryUsed", ctypes.c_size_t)]
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
        kernel.CreateJobObjectW.restype = wintypes.HANDLE
        kernel.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
        kernel.SetInformationJobObject.restype = wintypes.BOOL
        kernel.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
        kernel.AssignProcessToJobObject.restype = wintypes.BOOL
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel.CloseHandle.restype = wintypes.BOOL
        handle = kernel.CreateJobObjectW(None, None)
        if not handle:
            raise _error("provider_process_isolation", "Could not create an owned inference process group.")
        limits = Extended()
        limits.BasicLimitInformation.LimitFlags = 0x2000  # KILL_ON_JOB_CLOSE; no RAM hard limit.
        if not kernel.SetInformationJobObject(handle, 9, ctypes.byref(limits), ctypes.sizeof(limits)) or not kernel.AssignProcessToJobObject(handle, int(process._handle)):
            kernel.CloseHandle(handle)
            raise _error("provider_process_isolation", "Could not isolate the owned inference process.")
        self.kernel, self.handle = kernel, handle

    def start(self, process):
        """Resume the initially suspended owned process after Job assignment.

        Assigning after normal launch races launchers that create a child before
        Popen returns. Suspending avoids a descendant escaping the owned Job.
        """
        if self.handle is None:
            return
        from ctypes import wintypes
        class ThreadEntry(ctypes.Structure):
            _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD),
                        ("th32ThreadID", wintypes.DWORD), ("th32OwnerProcessID", wintypes.DWORD),
                        ("tpBasePri", wintypes.LONG), ("tpDeltaPri", wintypes.LONG),
                        ("dwFlags", wintypes.DWORD)]
        kernel = self.kernel
        kernel.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
        kernel.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        kernel.Thread32First.argtypes = [wintypes.HANDLE, ctypes.POINTER(ThreadEntry)]
        kernel.Thread32First.restype = wintypes.BOOL
        kernel.Thread32Next.argtypes = [wintypes.HANDLE, ctypes.POINTER(ThreadEntry)]
        kernel.Thread32Next.restype = wintypes.BOOL
        kernel.OpenThread.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel.OpenThread.restype = wintypes.HANDLE
        kernel.ResumeThread.argtypes = [wintypes.HANDLE]
        kernel.ResumeThread.restype = wintypes.DWORD
        snapshot = kernel.CreateToolhelp32Snapshot(0x00000004, 0)  # TH32CS_SNAPTHREAD
        if snapshot == ctypes.c_void_p(-1).value:
            raise _error("provider_process_isolation", "Could not start the isolated inference process.")
        try:
            entry = ThreadEntry()
            entry.dwSize = ctypes.sizeof(entry)
            exists = kernel.Thread32First(snapshot, ctypes.byref(entry))
            while exists:
                if entry.th32OwnerProcessID == process.pid:
                    thread = kernel.OpenThread(0x0002, False, entry.th32ThreadID)
                    if thread:
                        try:
                            if kernel.ResumeThread(thread) != 0xffffffff:
                                return
                        finally:
                            kernel.CloseHandle(thread)
                exists = kernel.Thread32Next(snapshot, ctypes.byref(entry))
        finally:
            kernel.CloseHandle(snapshot)
        raise _error("provider_process_isolation", "Could not resume the owned inference process.")

    def close(self):
        if self.handle is not None:
            self.kernel.CloseHandle(self.handle)
            self.handle = None


def _stop_process(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def _run_local(profile, task, stage, image, size, prompt, cancel_event, callback):
    padded, padding = _edge_pad(image, 32)
    input_path, raw = stage / "input.png", stage / "raw.png"
    padded.save(input_path, format="PNG")
    command = [str(Path(profile["executable"]).resolve()), "-m", str(Path(profile["model_dir"]).resolve()),
               "-g", str(profile["gpu"]), "-i", str(input_path), "-s", f"{padded.width},{padded.height}",
               "-l", str(profile["steps"]), "-w", str(profile["cfg"]), "-r", str(profile["seed"]),
               "-p", prompt, "-o", str(raw)]
    if profile["lora_path"]:
        command += ["--lora", str(Path(profile["lora_path"]).resolve()), "--lora-scale", str(profile["lora_scale"])]
    flags = (0x08000000 | 0x00004000 | 0x00000004) if os.name == "nt" else 0
    process, job = None, None
    lines = queue.Queue(maxsize=64)
    try:
        process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                   stderr=subprocess.STDOUT, cwd=stage, shell=False, creationflags=flags)
        job = _OwnedWindowsJob(process)
        job.start(process)
        if os.name != "nt" and hasattr(os, "setpriority"):
            try:
                os.setpriority(os.PRIO_PROCESS, process.pid, 10)
            except OSError:
                pass
        def drain():
            try:
                while True:
                    line = process.stdout.readline(4096)
                    if not line:
                        return
                    try:
                        lines.put_nowait(line.decode("utf-8", errors="replace"))
                    except queue.Full:
                        pass
            except OSError:
                return
        reader = threading.Thread(target=drain, daemon=True)
        reader.start()
        started, last = time.monotonic(), -1
        _emit(callback, stage="running", provider_id=profile["id"], pid=process.pid,
              progress=0, padded_size=list(padded.size), padding=padding)
        while process.poll() is None:
            _cancelled(cancel_event)
            if time.monotonic() - started > profile["timeout_seconds"]:
                raise _error("generation_timeout", "Local generation timed out; its owned process was stopped.")
            try:
                line = lines.get(timeout=.05)
            except queue.Empty:
                continue
            # Do not forward model stdout, prompts or environment variables into logs.
            match = re.search(r"(?<![0-9])([0-9]{1,3}(?:\.[0-9]+)?)\s*%", line)
            if match:
                progress = min(99, max(0, float(match.group(1))))
                if progress > last:
                    _emit(callback, stage="running", provider_id=profile["id"], progress=progress / 100)
                    last = progress
        if process.returncode:
            raise _error("generation_process_failed", "Local generation exited unsuccessfully (code " + str(process.returncode) + ").")
        _cancelled(cancel_event)
    except WorkflowError:
        raise
    except Exception:
        raise _error("generation_process_failed", "Could not start or communicate with the configured local generator.")
    finally:
        if process is not None:
            _stop_process(process)
        if job is not None:
            job.close()
        if process is not None and process.stdout is not None:
            process.stdout.close()
    generated = _decode_output(raw)
    if generated.size != padded.size:
        raise _error("generation_output_geometry", "Local output differs from its recorded padded canvas.")
    left, top, _, _ = padding
    result = generated.crop((left, top, left + size[0], top + size[1]))
    return result, {"policy": "known_grid_padding_crop", "grid": 32,
                    "input_size": list(size), "padded_size": list(padded.size), "padding": padding,
                    "output_size": list(result.size), "resampled": False}


def _decode_output(path):
    try:
        if not path.is_file() or not 0 < path.stat().st_size <= MAX_OUTPUT_BYTES:
            raise _error("generation_output_limit", "Generated image is missing or exceeds its size limit.")
        with Image.open(path) as source:
            if source.width * source.height > MAX_PIXELS or getattr(source, "n_frames", 1) != 1:
                raise _error("generation_output_limit", "Generated image dimensions or frame count exceed the supported limit.")
            source.load()
            output = source.convert("RGBA")
            output.info = dict(source.info)
            return output
    except WorkflowError:
        raise
    except Exception:
        raise _error("generation_output_invalid", "Generator returned an invalid image.")


def _multipart(data, prompt, profile, references=None):
    boundary = "naturalshaping" + uuid.uuid4().hex
    parts = []
    for name, value in (("model", profile["model"]), ("prompt", prompt), ("size", profile["size"]),
                        ("quality", profile["quality"]), ("output_format", "png")):
        parts += [(f"--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").encode("utf-8")]
    for index, payload in enumerate([data, *(references or [])]):
        filename = "input.png" if index == 0 else f"reference-{index}.png"
        parts += [(f"--{boundary}\r\nContent-Disposition: form-data; name=\"image[]\"; filename=\"{filename}\"\r\nContent-Type: image/png\r\n\r\n").encode("ascii"), payload, b"\r\n"]
    parts.append(f"--{boundary}--\r\n".encode("ascii"))
    return b"".join(parts), "multipart/form-data; boundary=" + boundary


def _http_edit(profile, data, prompt, event, callback, references=None):
    key = os.environ.get(profile["api_key_env"], "")
    if not key.strip() or "\r" in key or "\n" in key:
        raise _error("generation_credentials_missing", "The configured API key environment variable is missing or invalid.")
    parsed = urlsplit(profile["base_url"])
    body, content_type = _multipart(data, prompt, profile, references)
    shared, finished, stopping = {}, queue.Queue(maxsize=1), threading.Event()
    began = time.monotonic()
    def network():
        connection = None
        try:
            cls = http.client.HTTPSConnection if parsed.scheme == "https" else http.client.HTTPConnection
            connection = cls(parsed.hostname, parsed.port, timeout=min(10, profile["timeout_seconds"]))
            shared["connection"] = connection
            connection.connect()
            if stopping.is_set() or (event is not None and event.is_set()):
                return
            remaining = max(.1, profile["timeout_seconds"] - (time.monotonic() - began))
            connection.sock.settimeout(remaining)
            connection.request("POST", (parsed.path.rstrip("/") + "/images/edits") or "/images/edits", body=body,
                               headers={"Authorization": "Bearer " + key, "Content-Type": content_type,
                                        "Accept": "application/json"})
            response = connection.getresponse()
            if 300 <= response.status <= 399:
                finished.put(("error", "generation_redirect_rejected"))
                return
            if response.status < 200 or response.status >= 300:
                # Error bodies can contain echoed secrets/prompts; never surface them.
                finished.put(("error", "generation_http_" + str(response.status)))
                return
            length = response.getheader("Content-Length")
            if length and (not length.isdigit() or int(length) > MAX_RESPONSE_BYTES):
                finished.put(("error", "generation_response_limit"))
                return
            payload = bytearray()
            while True:
                chunk = response.read(min(65536, MAX_RESPONSE_BYTES + 1 - len(payload)))
                if not chunk:
                    break
                payload.extend(chunk)
                if len(payload) > MAX_RESPONSE_BYTES:
                    finished.put(("error", "generation_response_limit"))
                    return
            finished.put(("ok", bytes(payload)))
        except (TimeoutError, socket.timeout):
            try:
                finished.put_nowait(("error", "generation_timeout"))
            except queue.Full:
                pass
        except Exception:
            try:
                finished.put_nowait(("error", "generation_network_failed"))
            except queue.Full:
                pass
        finally:
            if connection is not None:
                connection.close()
    worker = threading.Thread(target=network, daemon=True, name="natural-shaping-http")
    _emit(callback, stage="requesting", provider_id=profile["id"], progress=0)
    worker.start()
    try:
        while True:
            _cancelled(event)
            if time.monotonic() - began > profile["timeout_seconds"]:
                raise _error("generation_timeout", "Cloud image request timed out.")
            try:
                state, result = finished.get(timeout=.05)
                break
            except queue.Empty:
                continue
        if state == "error":
            raise _error(result, "Cloud image request failed; check endpoint, model, credentials and provider availability.")
        try:
            response = json.loads(result)
            encoded = response["data"][0]["b64_json"]
            if not isinstance(encoded, str) or len(encoded) > MAX_RESPONSE_BYTES:
                raise ValueError()
            decoded = base64.b64decode(encoded, validate=True)
            if not 0 < len(decoded) <= MAX_OUTPUT_BYTES:
                raise ValueError()
            return decoded
        except (ValueError, TypeError, KeyError, IndexError, binascii.Error):
            raise _error("generation_response_invalid", "Cloud provider did not return a valid base64 image.")
    finally:
        stopping.set()
        connection = shared.get("connection")
        if connection is not None:
            sock = connection.sock
            if sock is not None:
                try:
                    sock.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
            connection.close()
        worker.join(timeout=1)


def _publish_image(image, output):
    if output.exists() or output.is_symlink():
        raise _error("generation_output_exists", "Output path already exists; existing results are never replaced.")
    from io import BytesIO
    buffer = BytesIO()
    image.save(buffer, format="PNG", icc_profile=image.info.get("icc_profile"))
    data = buffer.getvalue()
    if len(data) > MAX_OUTPUT_BYTES:
        raise _error("generation_output_limit", "Encoded generated image exceeds the supported limit.")
    created = False
    try:
        with output.open("xb") as handle:
            created = True
            handle.write(data)
    except FileExistsError:
        raise _error("generation_output_exists", "Output path already exists; existing results are never replaced.")
    except Exception:
        if created:
            output.unlink(missing_ok=True)
        raise _error("generation_output_write", "Could not save the generated image; no result was published.")
    return hashlib.sha256(data).hexdigest()


def run_provider(profile, task, output_path, cancel_event=None, progress_callback=None):
    profile = _profile(profile)
    _cancelled(cancel_event)
    if not profile["enabled"]:
        raise _error("provider_disabled", "The selected generation provider is disabled.")
    if profile["kind"] == "codex_bridge":
        raise _error("external_generation_required", "Claim this bridge task in Codex and import its completed image; no desktop model was called.")
    ready = probe_provider(profile)
    if not ready["ready"]:
        raise _error("provider_not_ready", "The selected generator is not configured or its local files/environment key are missing.")
    path, data, image, size, prompt = _task_input(task)
    reference_capability(profile, task.get("reference_images", []), required=True)
    reference_data = reference_inputs(task)
    if task.get("provider_id") != profile["id"]:
        raise _error("invalid_generation_task", "Task provider does not match its configuration snapshot.")
    output = Path(output_path).expanduser().resolve()
    if output == path or output.exists() or output.is_symlink():
        raise _error("generation_output_exists", "Output path must be a new file separate from the task input.")
    output.parent.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix=".natural-shaping-generation-", dir=output.parent))
    started = time.monotonic()
    try:
        if profile["kind"] == "qwen_ncnn":
            generated, geometry = _run_local(profile, task, stage, image, size, prompt, cancel_event, progress_callback)
        else:
            raw = stage / "raw.png"
            payload = _http_edit(profile, data, prompt, cancel_event, progress_callback, reference_data) if reference_data else _http_edit(profile, data, prompt, cancel_event, progress_callback)
            raw.write_bytes(payload)
            generated = _decode_output(raw)
            if abs(generated.width * size[1] - generated.height * size[0]) > max(size):
                unaligned = output.with_name(output.stem + ".unaligned.png")
                _publish_image(generated, unaligned)
                failure = _error("requires_alignment", "Cloud image aspect ratio differs from the prepared task. Align explicitly before importing. Raw image: " + str(unaligned))
                failure.details = {"raw_output_path": str(unaligned), "output_size": list(generated.size), "target_size": list(size)}
                raise failure
            geometry = {"policy": "same_aspect_native", "target_size": list(size),
                        "output_size": list(generated.size), "resampled": False}
        _cancelled(cancel_event)
        digest = _publish_image(generated, output)
        _emit(progress_callback, stage="succeeded", provider_id=profile["id"], progress=1)
        return {"output_path": str(output), "sha256": digest, "provider_id": profile["id"],
                "width": generated.width, "height": generated.height, "geometry": geometry,
                "elapsed_seconds": round(time.monotonic() - started, 3)}
    finally:
        shutil.rmtree(stage)
