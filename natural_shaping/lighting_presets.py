"""Portable lighting starting points: parameters only, no photo locations.

The caller must explicitly bind every zone to a region on the current photo.
Loading/binding never opens or modifies a photograph, makes a plan, or renders.
"""

import copy
import inspect
import json

from .errors import WorkflowError
from .images import number
from .lighting import MAX_ZONES, ROLES, _zones
from .personal_presets import _portable, _root
from .presets import recipe_id, text
from .retouch import _parameters
from .storage import atomic_json, now, project_lock, safe_path
from .tone_presets import _subject

_FILE = "lighting-presets.json"
_MAX_BYTES = 512 * 1024
_MAX_ITEMS = 128
OPERATIONS = {"lighting_template_list", "lighting_template_save", "lighting_template_load", "lighting_template_bind"}


def _template(value):
    if not isinstance(value, dict) or set(value) != {"global_parameters", "zones"}:
        raise WorkflowError("invalid_lighting_preset", "A lighting template accepts global_parameters and zones only.")
    zones = value["zones"]
    if not isinstance(zones, list) or len(zones) > MAX_ZONES:
        raise WorkflowError("invalid_lighting_preset", "A lighting template accepts at most 12 zones.")
    allowed = {"id", "role", "parameters", "feather", "shape", "color_preservation"}
    result, seen = [], set()
    for zone in zones:
        if not isinstance(zone, dict) or set(zone) - allowed:
            raise WorkflowError("invalid_lighting_preset", "Zone templates cannot include rectangles, masks or image data.")
        key = recipe_id(zone.get("id"))
        role = zone.get("role")
        if key in seen or not isinstance(role, str) or role not in ROLES:
            raise WorkflowError("invalid_lighting_preset", "Zone identifiers must be unique and roles supported.")
        seen.add(key)
        shape = zone.get("shape", "ellipse")
        if shape not in ("ellipse", "rect"):
            raise WorkflowError("invalid_lighting_preset", "Zone shape must be ellipse or rect.")
        result.append({"id": key, "role": role, "parameters": _parameters(zone.get("parameters")),
                       "feather": number(zone.get("feather", 48), "zone feather", 0, 512),
                       "shape": shape, "color_preservation": number(zone.get("color_preservation", .9),
                                                                         "color_preservation", 0, 1)})
    return {"global_parameters": _parameters(value["global_parameters"]), "zones": result}


def _read(root):
    path = safe_path(root, _FILE)
    if not path.exists():
        return {"schema_version": 1, "presets": []}
    try:
        if path.stat().st_size > _MAX_BYTES:
            raise ValueError("library too large")
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as exc:
        raise WorkflowError("invalid_lighting_presets", "Cannot read lighting templates: " + str(exc))
    if (not isinstance(data, dict) or set(data) != {"schema_version", "presets"}
            or type(data["schema_version"]) is not int or data["schema_version"] != 1
            or not isinstance(data["presets"], list) or len(data["presets"]) > _MAX_ITEMS):
        raise WorkflowError("invalid_lighting_presets", "Invalid lighting template library.")
    seen = set()
    for item in data["presets"]:
        if not isinstance(item, dict) or set(item) != {"id", "label", "subject_kind", "template", "created_at"}:
            raise WorkflowError("invalid_lighting_presets", "Malformed lighting template.")
        key = recipe_id(item["id"])
        _portable(text(item["label"], "preset label", 100))
        _subject(item["subject_kind"])
        if key in seen or not isinstance(item["created_at"], str) or _template(item["template"]) != item["template"]:
            raise WorkflowError("invalid_lighting_presets", "Invalid or duplicate lighting template.")
        seen.add(key)
    return data


def list_presets(library_root, subject_kind):
    subject_kind = _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        return {"subject_kind": subject_kind,
                "presets": copy.deepcopy([p for p in _read(root)["presets"] if p["subject_kind"] == subject_kind])}


def save_preset(library_root, id, label, subject_kind, template):
    key = recipe_id(id)
    label = _portable(text(label, "preset label", 100))
    subject_kind = _subject(subject_kind)
    template = _template(template)
    root = _root(library_root)
    with project_lock(root):
        data = _read(root)
        if any(p["id"] == key for p in data["presets"]):
            raise WorkflowError("lighting_preset_exists", "A template with this ID already exists.")
        if len(data["presets"]) >= _MAX_ITEMS:
            raise WorkflowError("invalid_lighting_presets", "Lighting template library is full.")
        item = {"id": key, "label": label, "subject_kind": subject_kind, "template": template, "created_at": now()}
        data["presets"].append(item)
        size = len((json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8"))
        if size > _MAX_BYTES:
            raise WorkflowError("invalid_lighting_presets", "Lighting template library would exceed its size limit.")
        atomic_json(safe_path(root, _FILE), data)
        return {"preset": copy.deepcopy(item)}


def load_preset(library_root, id, subject_kind):
    key, subject_kind = recipe_id(id), _subject(subject_kind)
    root = _root(library_root)
    with project_lock(root):
        item = next((p for p in _read(root)["presets"] if p["id"] == key and p["subject_kind"] == subject_kind), None)
        if item is None:
            raise WorkflowError("not_found", "Unknown lighting template for this subject.")
        return {"preset": copy.deepcopy(item)}


def bind_zones(template, bindings, image_size):
    """Bind each saved role once to a caller-provided rectangle for this photo.

    Optional mask IDs remain subject to lighting_preview's same-project,
    same-version and confirmed-plan checks. This function never creates masks.
    """
    template = _template(template)
    if (not isinstance(image_size, (list, tuple)) or len(image_size) != 2
            or any(type(v) is not int or v <= 0 for v in image_size)):
        raise WorkflowError("invalid_argument", "Image size must be two positive integer dimensions.")
    if not isinstance(bindings, list) or len(bindings) != len(template["zones"]):
        raise WorkflowError("invalid_argument", "Provide exactly one current-photo binding for every template zone.")
    by_id = {}
    for binding in bindings:
        if not isinstance(binding, dict) or set(binding) - {"id", "rect", "mask_id", "mask_feather"}:
            raise WorkflowError("invalid_argument", "Zone binding accepts only id, rect and optional current mask.")
        key = recipe_id(binding.get("id"))
        if key in by_id:
            raise WorkflowError("invalid_argument", "Each zone binding must be unique.")
        by_id[key] = binding
    zones = []
    for zone in template["zones"]:
        binding = by_id.pop(zone["id"], None)
        if binding is None:
            raise WorkflowError("invalid_argument", "Zone bindings must match the saved template IDs.")
        zones.append({**zone, **binding})
    if by_id:
        raise WorkflowError("invalid_argument", "Unexpected zone binding.")
    return {"global_parameters": copy.deepcopy(template["global_parameters"]),
            "zones": _zones(zones, image_size)}


def dispatch(request):
    """Explicit independent interface; not added to project automation."""
    if not isinstance(request, dict):
        raise WorkflowError("invalid_argument", "Provide a lighting template request object.")
    request = dict(request)
    op = request.pop("op", None)
    # Native panels include these fields to bind the UI request; the library
    # does not store them and never interprets either as an image input.
    request.pop("project", None)
    request.pop("expected_version", None)
    method = {"lighting_template_list": list_presets, "lighting_template_save": save_preset,
              "lighting_template_load": load_preset, "lighting_template_bind": bind_zones}.get(op)
    if method is None:
        raise WorkflowError("unknown_operation", "Unknown lighting template operation.")
    try:
        inspect.signature(method).bind(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc)) from exc
    return method(**request)


def _main():
    """Local JSON-on-stdin interface; this does not add an automation route."""
    import sys
    try:
        raw = sys.stdin.buffer.read(1024 * 1024 + 1)
        if len(raw) > 1024 * 1024:
            raise WorkflowError("invalid_argument", "Request exceeds the 1 MiB limit.")
        try:
            request = json.loads(raw.decode("utf-8"))
        except (UnicodeError, ValueError) as exc:
            raise WorkflowError("invalid_argument", "Request must be UTF-8 JSON.") from exc
        result = {"ok": True, "result": dispatch(request)}
        code = 0
    except WorkflowError as exc:
        result = {"ok": False, "error": {"code": exc.code, "message": exc.message}}
        code = 2
    sys.stdout.buffer.write((json.dumps(result, ensure_ascii=False, allow_nan=False) + "\n").encode("utf-8"))
    return code


if __name__ == "__main__":
    raise SystemExit(_main())
