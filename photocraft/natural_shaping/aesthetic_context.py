"""Bounded local taste hints; no library scan, model invocation or training consent."""

import json
from pathlib import Path
import copy

from PIL import Image

from .errors import WorkflowError
from .images import load_image, match_profile
from .presets import portable_text, recipe_id, text
from .storage import digest, file_digest


CATEGORIES = {"lighting", "makeup", "shape", "structure", "hair", "background", "delivery", "general"}
REFERENCE_TARGETS = {"lighting", "makeup", "shape", "composition", "texture", "prop_structure"}
MAX_REFERENCE_EDGE = 1024


def reference_selections(value):
    """Normalize explicit usage/identity/transfer choices; never infer consent."""
    if value is None:
        return []
    if not isinstance(value, list) or len(value) > 3:
        raise WorkflowError("invalid_aesthetic_reference", "Select at most three image references.")
    result, seen = [], set()
    for item in value:
        if not isinstance(item, dict) or set(item) != {"id", "targets", "identity", "scope"}:
            raise WorkflowError("invalid_aesthetic_reference", "Each reference needs id, targets, identity and scope.")
        key = recipe_id(item["id"])
        targets = item["targets"]
        if (key in seen or not isinstance(targets, list) or not 1 <= len(targets) <= len(REFERENCE_TARGETS)
                or any(not isinstance(target, str) or target not in REFERENCE_TARGETS for target in targets)
                or len(set(targets)) != len(targets)
                or not isinstance(item["identity"], str) or item["identity"] not in {"same_person", "different_person", "same_object"}
                or not isinstance(item["scope"], str) or item["scope"] not in {"local_only", "cloud_allowed"}):
            raise WorkflowError("invalid_aesthetic_reference", "Use unique references and explicit supported usage/identity/transfer choices.")
        seen.add(key)
        result.append({"id": key, "targets": sorted(targets), "identity": item["identity"], "scope": item["scope"]})
    return result


def reference_images(profile_path, profile_read_root, expected_context, style, tags):
    """Read up to three exact confirmed references through an explicit read root.

    The returned images have no original metadata. Personal source paths live
    only in this stack frame, and never in a task, public prompt or snapshot.
    """
    if (not isinstance(profile_path, (str, Path)) or not str(profile_path).strip()
            or not isinstance(profile_read_root, str) or not profile_read_root.strip()):
        raise WorkflowError("aesthetic_reference_configuration", "Image references require the configured profile and an authorized image read root.")
    context = aesthetic_profile(profile_path, style, tags, profile_read_root, maximum_reference_bytes=32 * 1024 * 1024)
    if not context["available"]:
        raise WorkflowError("aesthetic_reference_configuration", "The configured reference profile is unavailable.")
    if (context["profile_sha256"] != expected_context.get("profile_sha256")
            or context["references"] != expected_context.get("references", [])):
        raise WorkflowError("aesthetic_reference_changed", "Reference profile or image hashes changed after the source plan was confirmed; prepare a new plan.")
    profile_path = Path(profile_path).resolve()
    authorized = Path(profile_read_root).resolve()
    value = json.loads(profile_path.read_text(encoding="utf-8-sig"))
    if file_digest(profile_path) != context["profile_sha256"]:
        raise WorkflowError("aesthetic_reference_changed", "The reference profile changed while being read.")
    paths = {item["id"]: item["path"] for item in value.get("references", [])}
    result = []
    for item in context["references"]:
        source = Path(paths[item["id"]])
        source = (profile_path.parent / source if not source.is_absolute() else source).resolve()
        if not source.is_relative_to(authorized):
            raise WorkflowError("aesthetic_reference_scope", "A selected image is outside its authorized image read root.")
        if not source.is_file() or source.stat().st_size > 32 * 1024 * 1024:
            raise WorkflowError("aesthetic_reference_limit", "A selected image is missing or exceeds 32 MiB.")
        if file_digest(source) != item["sha256"]:
            raise WorkflowError("aesthetic_reference_changed", "A selected image changed after confirmation.")
        image = load_image(source)
        if file_digest(source) != item["sha256"]:
            raise WorkflowError("aesthetic_reference_changed", "A selected image changed during decoding.")
        if image.info.get("icc_profile"):
            image, _policy = match_profile(image, Image.new("RGBA", (1, 1)))
        image.thumbnail((MAX_REFERENCE_EDGE, MAX_REFERENCE_EDGE), Image.Resampling.LANCZOS)
        image.info = {}  # Strip EXIF, text, GPS and source color-profile metadata.
        result.append((copy.deepcopy(item), image))
    return result


def reference_prompt(references):
    if not references:
        return ""
    lines = ["Image 1 is the photograph to edit. Images 2 onward are selected reference photographs, not replacement subjects."]
    for index, item in enumerate(references, start=2):
        lines.append(f"Image {index} reference {item['id']}: borrow only {', '.join(item['targets'])}.")
        if item["identity"] == "same_object":
            lines.append("Same physical prop photographed from another view: use its actual part count, loop/scroll topology, joints, ornaments and support rods as design evidence. Reconstruct them in the target photo's own perspective, scale and grip; do not copy the reference viewpoint, person or pose. Keep real photographed overlap joints rather than smoothing them into a new design.")
        else:
            lines.append("Same-person continuity reference: retain the target photo's own pose, expression and costume." if item["identity"] == "same_person"
                         else "Different-person style reference: never copy that person's identity, face, body, costume or pose; interpret only the declared visual qualities on the target.")
    lines.append("Reference photographs grant no additional edit area: the confirmed task, hard protection and target identity remain authoritative.")
    return "\n".join(lines)


def reference_manifest(references):
    return digest(json.dumps(references, sort_keys=True, ensure_ascii=False, allow_nan=False).encode("utf-8"))


def _strings(value, name, limit=24, width=500):
    if not isinstance(value, list) or len(value) > limit:
        raise WorkflowError("invalid_aesthetic_profile", f"{name} must be a bounded list.")
    return [portable_text(text(item, name, width)) for item in value]


def aesthetic_profile(profile_path=None, style="natural", tags=None, profile_read_root=None, maximum_reference_bytes=None):
    """Read only an explicitly configured JSON, returning a small portable snapshot.

    Callers own access authorization for the configured path. Reference file names
    and personal store paths never enter the returned snapshot or project record.
    """
    if style not in {"natural", "highp"}:
        raise WorkflowError("invalid_argument", "Aesthetic style must be natural or highp.")
    tags = set(tags or [])
    if profile_read_root is not None and (not isinstance(profile_read_root, str) or not profile_read_root.strip()):
        raise WorkflowError("invalid_argument", "Reference read root must be an explicitly authorized directory.")
    read_root = Path(profile_read_root).resolve() if profile_read_root else None
    absent = {"available": False, "profile_sha256": None, "label": "通用精修标准",
              "preferences": [], "references": [], "source": "generic"}
    if not profile_path:
        return absent
    path = Path(profile_path)
    if not path.is_file():
        return absent
    try:
        if path.stat().st_size > 256 * 1024:
            raise WorkflowError("invalid_aesthetic_profile", "The configured aesthetic JSON is too large.")
        raw = path.read_bytes()
        value = json.loads(raw.decode("utf-8-sig"))
    except (OSError, UnicodeError, ValueError):
        raise WorkflowError("invalid_aesthetic_profile", "The configured aesthetic JSON could not be read.")
    if not isinstance(value, dict) or set(value) - {"schema_version", "label", "preferences", "references"} or value.get("schema_version") != 1:
        raise WorkflowError("invalid_aesthetic_profile", "Aesthetic profiles require schema_version 1 and bounded preferences/references.")
    label = portable_text(text(value.get("label", "本地审美偏好"), "profile label", 120))
    preferences, references = value.get("preferences", []), value.get("references", [])
    if not isinstance(preferences, list) or len(preferences) > 48 or not isinstance(references, list) or len(references) > 24:
        raise WorkflowError("invalid_aesthetic_profile", "Profile allows at most 48 preferences and 24 references.")
    selected, selected_refs, seen = [], [], set()
    for item in preferences:
        if not isinstance(item, dict) or set(item) - {"id", "category", "guidance", "avoid", "styles", "tags"}:
            raise WorkflowError("invalid_aesthetic_profile", "Unknown preference field.")
        key = recipe_id(item.get("id"))
        if key in seen or item.get("category", "general") not in CATEGORIES:
            raise WorkflowError("invalid_aesthetic_profile", "Preference ids must be unique and categories supported.")
        seen.add(key)
        styles = _strings(item.get("styles", ["natural", "highp"]), "styles", 2, 20)
        if not styles or set(styles) - {"natural", "highp"}:
            raise WorkflowError("invalid_aesthetic_profile", "Preference styles must be natural/highp.")
        item_tags = _strings(item.get("tags", []), "tags", 24, 64)
        entry = {"id": key, "category": item.get("category", "general"),
                 "guidance": portable_text(text(item.get("guidance"), "guidance", 800)),
                 "avoid": _strings(item.get("avoid", []), "avoid", 8, 300)}
        if style in styles and (not item_tags or tags.intersection(item_tags)) and len(selected) < 8:
            selected.append(entry)
    seen = set()
    for item in references:
        if not isinstance(item, dict) or set(item) - {"id", "label", "path", "tags", "styles"}:
            raise WorkflowError("invalid_aesthetic_profile", "Unknown reference field.")
        key = recipe_id(item.get("id"))
        if key in seen:
            raise WorkflowError("invalid_aesthetic_profile", "Reference ids must be unique.")
        seen.add(key)
        ref_label = portable_text(text(item.get("label", key), "reference label", 120))
        item_tags = _strings(item.get("tags", []), "reference tags", 24, 64)
        styles = _strings(item.get("styles", ["natural", "highp"]), "reference styles", 2, 20)
        if not styles or set(styles) - {"natural", "highp"}:
            raise WorkflowError("invalid_aesthetic_profile", "Reference styles must be natural/highp.")
        if style not in styles or (item_tags and not tags.intersection(item_tags)) or len(selected_refs) >= 3:
            continue
        if not isinstance(item.get("path"), str) or not item["path"].strip():
            raise WorkflowError("invalid_aesthetic_profile", "Reference path must identify a local image.")
        reference = Path(item["path"])
        if not reference.is_absolute():
            reference = path.parent / reference
        reference = reference.resolve()
        if read_root is not None and not reference.is_relative_to(read_root):
            raise WorkflowError("aesthetic_reference_scope", "An aesthetic reference is outside the authorized image read root.")
        if not reference.is_file():
            # Moving a personal reference does not disable generic standards.
            continue
        if reference.suffix.lower() not in {".png", ".jpg", ".jpeg", ".webp", ".tif", ".tiff", ".bmp"}:
            raise WorkflowError("invalid_aesthetic_profile", "Aesthetic references must be raster images.")
        if maximum_reference_bytes is not None and reference.stat().st_size > maximum_reference_bytes:
            raise WorkflowError("aesthetic_reference_limit", "A selected image reference exceeds the supported file size.")
        image = load_image(reference)
        selected_refs.append({"id": key, "label": ref_label, "sha256": file_digest(reference),
                              "width": image.width, "height": image.height})
    return {"available": True, "profile_sha256": digest(raw), "label": label,
            "preferences": selected, "references": selected_refs, "source": "configured_local_snapshot"}
