"""Cross-project starting points combining a task recipe and light/color settings.

The saved bundle is a snapshot, so later edits/deletions of either component
cannot silently change it. It never stores image coordinates or modifies pixels.
"""

import copy
import inspect
import json

from .errors import WorkflowError
from .personal_presets import _load as _load_tasks, _root, _recipe, _portable
from .images import number
from .presets import recipe_id, text
from .retouch import _parameters
from .storage import atomic_json, now, project_lock, safe_path, _is_link_or_reparse
from .tone_presets import _read as _load_tones, _subject

OPERATIONS = {"workflow_preset_list", "workflow_preset_save", "workflow_preset_load",
              "workflow_preset_favorite_set", "workflow_preset_favorite_load", "workflow_preset_favorite_save", "workflow_preset_favorite_delete"}
_MAX_BYTES = 512 * 1024
_MAX_ITEMS = 128
_FAVORITES_FILE = "workflow-favorites.json"
_FAVORITES_V2_FILE = "workflow-favorites-v2.json"
_FAVORITES_MAX_BYTES = 512 * 1024
_BUNDLE_FIELDS = {"id", "label", "subject_kind", "recipe", "parameters", "created_at"}


def delivery_settings(value):
    """Older presets read as PNG without rewriting the library."""
    value = {} if value is None else value
    if not isinstance(value, dict) or set(value) - {"format", "jpeg_quality"}:
        raise WorkflowError("invalid_argument", "交付设置支持 PNG 或 JPEG 格式及 JPEG 质量。")
    format_name = value.get("format", "PNG")
    if format_name not in ("PNG", "JPEG"):
        raise WorkflowError("invalid_argument", "交付格式须为 PNG 或 JPEG。")
    quality = number(value.get("jpeg_quality", 94), "JPEG quality", 65, 100)
    if not quality.is_integer():
        raise WorkflowError("invalid_argument", "JPEG 质量须为整数。")
    return {"format": format_name, "jpeg_quality": int(quality)}


def _validate_bundles(items):
    if not isinstance(items, list) or len(items) > _MAX_ITEMS:
        raise WorkflowError("invalid_workflow_presets", "Invalid combined preset library.")
    seen = set()
    for item in items:
        if not isinstance(item, dict) or set(item) - {"delivery"} != _BUNDLE_FIELDS:
            raise WorkflowError("invalid_workflow_presets", "Malformed combined preset.")
        key = recipe_id(item["id"])
        _portable(text(item["label"], "preset label", 100))
        _subject(item["subject_kind"])
        if key in seen or not isinstance(item["created_at"], str) or _recipe(item["recipe"]) != item["recipe"] or _parameters(item["parameters"]) != item["parameters"]:
            raise WorkflowError("invalid_workflow_presets", "Invalid combined preset data.")
        if "delivery" in item and delivery_settings(item["delivery"]) != item["delivery"]:
            raise WorkflowError("invalid_workflow_presets", "Invalid saved delivery settings.")
        seen.add(key)
    return seen


def _load(root):
    path = safe_path(root, "workflow-presets.json")
    if not path.exists():
        return {"schema_version": 1, "presets": []}
    try:
        if path.stat().st_size > _MAX_BYTES:
            raise ValueError("library too large")
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as exc:
        raise WorkflowError("invalid_workflow_presets", "Cannot read combined presets: " + str(exc))
    if not isinstance(data, dict) or set(data) != {"schema_version", "presets"} or data["schema_version"] != 1 or not isinstance(data["presets"], list) or len(data["presets"]) > _MAX_ITEMS:
        raise WorkflowError("invalid_workflow_presets", "Invalid combined preset library.")
    _validate_bundles(data["presets"])
    return data


def _all_bundles(root):
    base = _load(root)["presets"]
    favorites = _load_favorites(root)
    extra = favorites.get("presets", [])
    if {p["id"] for p in base}.intersection(p["id"] for p in extra) or len(base) + len(extra) > _MAX_ITEMS:
        raise WorkflowError("invalid_workflow_presets", "Combined preset libraries conflict or exceed the item limit.")
    return base + extra, favorites


def list_presets(library_root, subject_kind):
    subject_kind = _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        bundles, favorites = _all_bundles(root)
        tasks = _load_tasks(root)["presets"]
        tones = _load_tones(root)["presets"]
        def choices(items):
            return [{"id": p["id"], "label": p["label"]} for p in items if p["subject_kind"] == subject_kind]
        return {"subject_kind": subject_kind, "presets": copy.deepcopy([p for p in bundles if p["subject_kind"] == subject_kind]), "task_choices": choices(tasks), "tone_choices": choices(tones),
                "direct_ids": [p["id"] for p in favorites.get("presets", []) if p["subject_kind"] == subject_kind]}


def save_preset(library_root, id, label, subject_kind, task_id, tone_id, delivery=None):
    key, task_id, tone_id = recipe_id(id), recipe_id(task_id), recipe_id(tone_id)
    label = _portable(text(label, "preset label", 100))
    subject_kind = _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        data = _load(root)
        bundles, _ = _all_bundles(root)
        if any(p["id"] == key for p in bundles):
            raise WorkflowError("workflow_preset_exists", "Combined preset already exists; save under a new ID.")
        if len(bundles) >= _MAX_ITEMS:
            raise WorkflowError("invalid_workflow_presets", "Combined preset library is full.")
        task = next((p for p in _load_tasks(root)["presets"] if p["id"] == task_id and p["subject_kind"] == subject_kind), None)
        tone = next((p for p in _load_tones(root)["presets"] if p["id"] == tone_id and p["subject_kind"] == subject_kind), None)
        if task is None or tone is None:
            raise WorkflowError("not_found", "Both selected presets must exist for the chosen subject.")
        item = {"id": key, "label": label, "subject_kind": subject_kind, "recipe": _recipe(task["recipe"]), "parameters": _parameters(tone["parameters"]), "created_at": now()}
        if delivery is not None:
            item["delivery"] = delivery_settings(delivery)
        data["presets"].append(item)
        if len((json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")) > _MAX_BYTES:
            raise WorkflowError("invalid_workflow_presets", "Combined preset library would exceed its size limit.")
        atomic_json(safe_path(root, "workflow-presets.json"), data)
        return {"preset": copy.deepcopy(item)}


def load_preset(library_root, id, subject_kind):
    key, subject_kind = recipe_id(id), _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        bundles, _ = _all_bundles(root)
        item = next((p for p in bundles if p["id"] == key and p["subject_kind"] == subject_kind), None)
        if item is None:
            raise WorkflowError("not_found", "Unknown combined preset for this subject.")
        return {"preset": copy.deepcopy(item)}


def _load_favorites(root):
    entry = root / _FAVORITES_V2_FILE
    try:
        entry.lstat()
        if _is_link_or_reparse(entry):
            raise WorkflowError("invalid_workflow_favorites", "Favorite library cannot be a link.")
        path = safe_path(root, _FAVORITES_V2_FILE)
    except FileNotFoundError:
        path = safe_path(root, _FAVORITES_FILE)
    except OSError as exc:
        raise WorkflowError("invalid_workflow_favorites", "Cannot inspect favorite library.") from exc
    is_v2 = path.name == _FAVORITES_V2_FILE
    if not is_v2:
        try:
            path.lstat()
        except FileNotFoundError:
            return {"schema_version": 1, "favorites": {}}
        except OSError as exc:
            raise WorkflowError("invalid_workflow_favorites", "Cannot inspect favorite library.") from exc
    try:
        if path.stat().st_size > (_FAVORITES_MAX_BYTES if is_v2 else 4096):
            raise ValueError("favorites index too large")
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as exc:
        raise WorkflowError("invalid_workflow_favorites", "Cannot read favorite index: " + str(exc)) from exc
    if (not isinstance(data, dict) or type(data.get("schema_version")) is not int
            or data.get("schema_version") not in (1, 2)
            or data.get("schema_version") != (2 if is_v2 else 1)
            or set(data) != ({"schema_version", "favorites"} if data["schema_version"] == 1 else {"schema_version", "favorites", "presets"})
            or not isinstance(data["favorites"], dict)
            or set(data["favorites"]) - {"portrait", "figurine"}):
        raise WorkflowError("invalid_workflow_favorites", "Invalid favorite index.")
    try:
        for value in data["favorites"].values():
            recipe_id(value)
    except WorkflowError as exc:
        raise WorkflowError("invalid_workflow_favorites", "Invalid favorite index.") from exc
    if data["schema_version"] == 2:
        _validate_bundles(data["presets"])
    return data


def set_favorite(library_root, subject_kind, id):
    """Set one existing bundle or clear the category with explicit null."""
    subject_kind = _subject(subject_kind)
    key = None if id is None else recipe_id(id)
    root = _root(library_root)
    with project_lock(root):
        bundles, favorites = _all_bundles(root)
        # Validate the library even on clear, and never set a dangling or
        # incorrectly classified pointer. Both files share the same lock.
        if key is not None and not any(p["id"] == key and p["subject_kind"] == subject_kind for p in bundles):
            raise WorkflowError("not_found", "Unknown combined preset for this subject.")
        if key is None:
            favorites["favorites"].pop(subject_kind, None)
        else:
            favorites["favorites"][subject_kind] = key
        atomic_json(safe_path(root, _FAVORITES_V2_FILE if favorites["schema_version"] == 2 else _FAVORITES_FILE), favorites)
        return {"subject_kind": subject_kind, "set": key is not None}


def load_favorite(library_root, subject_kind):
    """Resolve the selected category from its current validated library."""
    subject_kind = _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        bundles, favorites = _all_bundles(root)
        key = favorites["favorites"].get(subject_kind)
        item = next((p for p in bundles if p["id"] == key and p["subject_kind"] == subject_kind), None)
        if item is None:
            raise WorkflowError("not_found", "No available favorite for this subject; choose a saved combination.")
        return {"preset": copy.deepcopy(item)}


def save_favorite(library_root, id, label, subject_kind, recipe, parameters, delivery=None):
    """Atomically save a portable snapshot and set its category favorite.

    Directly saved snapshots and references share one atomic sidecar; neither
    legacy workflow-presets.json nor the old favorites index is rewritten.
    """
    key, subject_kind = recipe_id(id), _subject(subject_kind)
    label = _portable(text(label, "preset label", 100))
    recipe, parameters = _recipe(recipe), _parameters(parameters)
    root = _root(library_root)
    with project_lock(root):
        bundles, favorites = _all_bundles(root)
        if any(p["id"] == key for p in bundles):
            raise WorkflowError("workflow_preset_exists", "Combined preset already exists; save under a new ID.")
        if len(bundles) >= _MAX_ITEMS:
            raise WorkflowError("invalid_workflow_presets", "Combined preset library is full.")
        item = {"id": key, "label": label, "subject_kind": subject_kind, "recipe": recipe,
                "parameters": parameters, "created_at": now()}
        if delivery is not None:
            item["delivery"] = delivery_settings(delivery)
        result = {"schema_version": 2, "favorites": dict(favorites["favorites"]),
                  "presets": list(favorites.get("presets", [])) + [item]}
        result["favorites"][subject_kind] = key
        if len((json.dumps(result, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")) > _FAVORITES_MAX_BYTES:
            raise WorkflowError("invalid_workflow_favorites", "Favorite library would exceed its size limit.")
        atomic_json(safe_path(root, _FAVORITES_V2_FILE), result)
        return {"preset": copy.deepcopy(item)}


def delete_favorite_snapshot(library_root, id, subject_kind, expected):
    """Delete only the selected direct-save snapshot if it is unchanged."""
    key, subject_kind = recipe_id(id), _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        _, favorites = _all_bundles(root)
        items = favorites.get("presets", [])
        item = next((p for p in items if p["id"] == key and p["subject_kind"] == subject_kind), None)
        if item is None:
            raise WorkflowError("not_found", "Directly saved combination no longer exists for this subject.")
        try:
            same = isinstance(expected, dict) and json.dumps(item, sort_keys=True, allow_nan=False) == json.dumps(expected, sort_keys=True, allow_nan=False)
        except (TypeError, ValueError):
            same = False
        if not same:
            raise WorkflowError("workflow_preset_conflict", "The selected combination changed; reload before deleting.")
        result = copy.deepcopy(favorites)
        result["presets"] = [p for p in result["presets"] if p["id"] != key]
        if result["favorites"].get(subject_kind) == key:
            del result["favorites"][subject_kind]
        atomic_json(safe_path(root, _FAVORITES_V2_FILE), result)
        return {"deleted_id": key, "subject_kind": subject_kind}


def dispatch(request):
    request = dict(request)
    op = request.pop("op", None)
    request.pop("project", None)
    request.pop("expected_version", None)
    method = {"workflow_preset_list": list_presets, "workflow_preset_save": save_preset,
              "workflow_preset_load": load_preset, "workflow_preset_favorite_set": set_favorite,
              "workflow_preset_favorite_load": load_favorite, "workflow_preset_favorite_save": save_favorite,
              "workflow_preset_favorite_delete": delete_favorite_snapshot}.get(op)
    if method is None:
        raise WorkflowError("unknown_operation", "Unknown combined preset operation.")
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))
    return method(**request)
