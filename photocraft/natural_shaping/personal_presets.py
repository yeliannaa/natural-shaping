"""Small cross-project task-preset library in an explicitly selected local root.

Only task text and bounded blend settings are shared. Per-image offsets are
reset; masks, image assets, geometry and model credentials are not stored.
"""

import copy
import json
from pathlib import Path
import re

from .errors import WorkflowError
from .presets import portable_text, recipe_id, text, validate_recipe
from .storage import atomic_json, now, project_lock, safe_path

_MAX_BYTES = 512 * 1024
_MAX_ITEMS = 128
_SUBJECTS = {"portrait", "figurine"}


def _portable(value):
    value = portable_text(value)
    # Reject common explicit paths and embedded image payloads in addition to
    # absolute paths/credentials handled by the shared recipe validator.
    if re.search(r"(?i)(?:data:image/|\\\\|(?:^|\s)\.{1,2}[\\/]|(?:^|\s)/[a-z0-9_.-]+(?:/[a-z0-9_.-]+)*|\b[a-z0-9_.-]+\\[a-z0-9_.-]+|\b[a-z0-9_.-]+\.(?:jpe?g|png|webp|tiff?|psd)\b)", value):
        raise WorkflowError("invalid_recipe", "Remove image filenames, embedded images and local paths before saving a personal preset.")
    return value


def _root(value):
    if not isinstance(value, str) or not value.strip():
        raise WorkflowError("invalid_argument", "An explicit local personal-preset directory is required.")
    root = Path(value).expanduser().resolve()
    root.mkdir(parents=True, exist_ok=True)
    return root


def _recipe(value):
    recipe = validate_recipe(value)
    # Offsets and scale refer to the source photograph and never carry over.
    recipe["alignment"] = {"dx": 0, "dy": 0, "scale": 1}
    combined = _portable("\n".join([recipe["prompt"], *recipe["protect"], *(r["label"] for r in recipe["risks"])]))
    if re.search(r"(?i)\b[xy]\s*[:=]\s*-?\d|\[\s*-?\d+\s*,\s*-?\d+\s*[,\]]", combined):
        raise WorkflowError("invalid_recipe", "Remove photo-specific coordinates before saving a personal preset.")
    return recipe


def _load(root):
    path = safe_path(root, "presets.json")
    if not path.exists():
        return {"schema_version": 1, "presets": []}
    try:
        if path.stat().st_size > _MAX_BYTES:
            raise WorkflowError("invalid_personal_presets", "Personal preset library exceeds its size limit.")
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError, UnicodeError) as exc:
        raise WorkflowError("invalid_personal_presets", "Cannot read personal preset library: " + str(exc))
    if not isinstance(data, dict) or set(data) != {"schema_version", "presets"} or data["schema_version"] != 1:
        raise WorkflowError("invalid_personal_presets", "Unsupported personal preset library format.")
    items = data["presets"]
    if not isinstance(items, list) or len(items) > _MAX_ITEMS:
        raise WorkflowError("invalid_personal_presets", "Personal preset list is invalid or too large.")
    seen = set()
    for item in items:
        if not isinstance(item, dict) or set(item) != {"id", "label", "subject_kind", "recipe", "updated_at"}:
            raise WorkflowError("invalid_personal_presets", "A personal preset is malformed.")
        key = recipe_id(item["id"])
        _portable(text(item["label"], "preset label", 200))
        if (key in seen or not isinstance(item["subject_kind"], str)
                or item["subject_kind"] not in _SUBJECTS or not isinstance(item["updated_at"], str)):
            raise WorkflowError("invalid_personal_presets", "A personal preset has an invalid identity or subject.")
        seen.add(key)
        if _recipe(item["recipe"]) != item["recipe"]:
            raise WorkflowError("invalid_personal_presets", "Personal preset contains image-specific alignment.")
    return data


def list_personal(root):
    root = _root(root)
    with project_lock(root):
        return copy.deepcopy(_load(root)["presets"])


def save_personal(root, id, label, subject_kind, recipe, replace=False):
    key = recipe_id(id)
    label = _portable(text(label, "preset label", 200))
    if not isinstance(subject_kind, str) or subject_kind not in _SUBJECTS:
        raise WorkflowError("invalid_argument", "Choose portrait or figurine for the personal preset.")
    if not isinstance(replace, bool):
        raise WorkflowError("invalid_argument", "replace must be boolean.")
    recipe = _recipe(recipe)
    root = _root(root)
    with project_lock(root):
        data = _load(root)
        existing = next((item for item in data["presets"] if item["id"] == key), None)
        if existing is not None and not replace:
            raise WorkflowError("personal_preset_exists", "This personal preset id already exists; update it explicitly or save with a new id.")
        if replace and existing is None:
            raise WorkflowError("not_found", "Cannot update a personal preset that does not exist.")
        if existing is not None and existing["subject_kind"] != subject_kind:
            raise WorkflowError("personal_preset_subject_mismatch", "Updating a preset cannot change its subject type.")
        if existing is None and len(data["presets"]) >= _MAX_ITEMS:
            raise WorkflowError("invalid_personal_presets", "Personal preset library is full.")
        item = {"id": key, "label": label, "subject_kind": subject_kind,
                "recipe": recipe, "updated_at": now()}
        if existing is not None:
            data["presets"] = [item if p["id"] == key else p for p in data["presets"]]
        else:
            data["presets"].append(item)
        serialized = (json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")
        if len(serialized) > _MAX_BYTES:
            raise WorkflowError("invalid_personal_presets", "Personal preset library would exceed its size limit.")
        atomic_json(safe_path(root, "presets.json"), data)
        return copy.deepcopy(item)


def get_personal(root, id, subject_kind):
    key = recipe_id(id)
    if not isinstance(subject_kind, str) or subject_kind not in _SUBJECTS:
        raise WorkflowError("invalid_argument", "Choose portrait or figurine for the personal preset.")
    item = next((p for p in list_personal(root) if p["id"] == key), None)
    if item is None:
        raise WorkflowError("not_found", "Unknown personal preset.")
    if item["subject_kind"] != subject_kind:
        raise WorkflowError("personal_preset_subject_mismatch", "This personal preset belongs to a different subject type.")
    return item
