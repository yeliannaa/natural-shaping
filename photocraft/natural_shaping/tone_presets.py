"""Local, cross-project light/color starting points; no image data or regions."""

import copy
import inspect
import json
from pathlib import Path

from .errors import WorkflowError
from .presets import portable_text, recipe_id, text
from .retouch import _parameters
from .storage import atomic_json, now, project_lock, safe_path

OPERATIONS = {"tone_preset_list", "tone_preset_save", "tone_preset_update", "tone_preset_delete"}
_MAX_BYTES = 256 * 1024
_MAX_ITEMS = 128
_SUBJECTS = {"portrait", "figurine"}


def _root(value):
    if not isinstance(value, str) or not value.strip():
        raise WorkflowError("invalid_argument", "An explicit local preset directory is required.")
    root = Path(value).expanduser().resolve()
    root.mkdir(parents=True, exist_ok=True)
    return root


def _subject(value):
    if not isinstance(value, str) or value not in _SUBJECTS:
        raise WorkflowError("invalid_argument", "Choose portrait or figurine.")
    return value


def _read(root):
    path = safe_path(root, "tone-presets.json")
    if not path.exists():
        return {"schema_version": 1, "presets": []}
    try:
        if path.stat().st_size > _MAX_BYTES:
            raise WorkflowError("invalid_tone_presets", "Tone preset library exceeds its size limit.")
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as exc:
        raise WorkflowError("invalid_tone_presets", "Cannot read tone preset library: " + str(exc))
    if (not isinstance(data, dict) or set(data) != {"schema_version", "presets"}
            or data["schema_version"] != 1 or not isinstance(data["presets"], list)
            or len(data["presets"]) > _MAX_ITEMS):
        raise WorkflowError("invalid_tone_presets", "Invalid tone preset library.")
    seen = set()
    for item in data["presets"]:
        if not isinstance(item, dict) or set(item) != {"id", "label", "subject_kind", "parameters", "created_at"}:
            raise WorkflowError("invalid_tone_presets", "Invalid tone preset entry.")
        key = recipe_id(item["id"])
        portable_text(text(item["label"], "preset label", 100))
        _subject(item["subject_kind"])
        if key in seen or not isinstance(item["created_at"], str) or _parameters(item["parameters"]) != item["parameters"]:
            raise WorkflowError("invalid_tone_presets", "Invalid or duplicate tone preset.")
        seen.add(key)
    return data


def list_presets(library_root, subject_kind):
    subject_kind = _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        return {"subject_kind": subject_kind, "presets": copy.deepcopy([item for item in _read(root)["presets"] if item["subject_kind"] == subject_kind])}


def save_preset(library_root, id, label, subject_kind, parameters):
    key = recipe_id(id)
    label = portable_text(text(label, "preset label", 100))
    subject_kind = _subject(subject_kind)
    parameters = _parameters(parameters)
    root = _root(library_root)
    with project_lock(root):
        data = _read(root)
        if any(item["id"] == key for item in data["presets"]):
            raise WorkflowError("tone_preset_exists", "A preset with this ID already exists.")
        if len(data["presets"]) >= _MAX_ITEMS:
            raise WorkflowError("invalid_tone_presets", "Tone preset library is full.")
        item = {"id": key, "label": label, "subject_kind": subject_kind,
                "parameters": parameters, "created_at": now()}
        data["presets"].append(item)
        if len((json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")) > _MAX_BYTES:
            raise WorkflowError("invalid_tone_presets", "Tone preset library would exceed its size limit.")
        atomic_json(safe_path(root, "tone-presets.json"), data)
        return {"preset": copy.deepcopy(item)}


def _current_item(data, key, subject_kind, expected):
    item = next((entry for entry in data["presets"] if entry["id"] == key), None)
    if item is None:
        raise WorkflowError("not_found", "This tone preset no longer exists. Reload the list.")
    if item["subject_kind"] != subject_kind or not isinstance(expected, dict) or item != expected:
        raise WorkflowError("tone_preset_changed", "The selected tone preset changed. Reload and apply it again.")
    return item


def update_preset(library_root, id, label, subject_kind, parameters, expected):
    key = recipe_id(id)
    label = portable_text(text(label, "preset label", 100))
    subject_kind = _subject(subject_kind)
    parameters = _parameters(parameters)
    root = _root(library_root)
    with project_lock(root):
        data = _read(root)
        item = _current_item(data, key, subject_kind, expected)
        item["label"] = label
        item["parameters"] = parameters
        if len((json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")) > _MAX_BYTES:
            raise WorkflowError("invalid_tone_presets", "Tone preset library would exceed its size limit.")
        atomic_json(safe_path(root, "tone-presets.json"), data)
        return {"preset": copy.deepcopy(item)}


def delete_preset(library_root, id, subject_kind, expected):
    key = recipe_id(id)
    subject_kind = _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        data = _read(root)
        _current_item(data, key, subject_kind, expected)
        data["presets"] = [item for item in data["presets"] if item["id"] != key]
        atomic_json(safe_path(root, "tone-presets.json"), data)
        return {"deleted_id": key, "subject_kind": subject_kind}


def dispatch(request):
    request = dict(request)
    op = request.pop("op", None)
    # A project is present because the panel is embedded in a project. It is
    # never stored in the personal preset or interpreted as image input.
    request.pop("project", None)
    request.pop("expected_version", None)
    method = {"tone_preset_list": list_presets, "tone_preset_save": save_preset,
              "tone_preset_update": update_preset, "tone_preset_delete": delete_preset}.get(op)
    if method is None:
        raise WorkflowError("unknown_operation", "Unknown tone preset operation.")
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)
