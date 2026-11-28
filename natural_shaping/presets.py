"""Small, portable task recipes. Model credentials and private taste are not recipes."""

import copy
import re

from .errors import WorkflowError
from .images import number


def _recipe(mode, scope, prompt, protect, risks, feather=3):
    return {"mode": mode, "scope": scope, "prompt": prompt, "protect": protect,
            "risks": [{"id": key, "label": label} for key, label in risks],
            "feather": feather, "opacity": 1, "alignment": {"dx": 0, "dy": 0, "scale": 1},
            "tone": {"enabled": False, "strength": .5, "max_shift": 16}}


BUILTINS = [
    {"id": "natural", "label": "自然美型", "builtin": True, "recipe": _recipe(
        "natural", "local", "Refine the confirmed target while retaining the person's recognizable features, makeup, costume, pose and scene lighting.",
        ["Unselected skin and makeup", "Costume and prop structure"],
        [("identity", "Recognizable features and makeup"), ("seam", "Continuous edges and scene lighting")])},
    {"id": "highp", "label": "高P精修", "builtin": True, "recipe": _recipe(
        "highp", "whole", "Create a coherent whole-image retouch following the confirmed face, hair, costume, lighting and composition plan. Retain recognizable features and credible anatomy.",
        ["Confirmed composition", "Prop topology and costume coverage"],
        [("identity", "Recognizable features, expression and coherent makeup"), ("structure", "Anatomy, costume and props"),
         ("light", "Coherent whole-image lighting")], 0)},
    {"id": "hair-cleanup", "label": "杂毛清理", "builtin": True, "recipe": _recipe(
        "natural", "local", "Tidy distracting flyaway hair only. Keep natural fine strands, hair volume, face shape, eyes, makeup, fabric and accessories unchanged.",
        ["Eyes, eyelashes and makeup", "Hair volume and costume texture"],
        [("hair", "Natural strand edges without halos"), ("makeup", "Protected face and costume unchanged")], 2)},
    {"id": "floor-cleanup", "label": "地板整理", "builtin": True, "recipe": _recipe(
        "natural", "local", "Remove localized floor distractions while keeping the floor's board lines, perspective, texture, shadows and surrounding exposure continuous.",
        ["Subject and costume", "Floor perspective and contact shadows"],
        [("floor", "Continuous floor lines and perspective"), ("seam", "No visible exposure or color seam")], 5)},
]


def text(value, label, limit=6000):
    if not isinstance(value, str) or not value.strip() or len(value) > limit:
        raise WorkflowError("invalid_argument", f"{label} must be a non-empty string up to {limit} characters.")
    return value.strip()


def recipe_id(value):
    if not isinstance(value, str) or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}", value):
        raise WorkflowError("invalid_recipe", "Recipe id must be a short portable name without paths.")
    return value


def portable_text(value):
    if re.search(r"(?i)(?:\b[a-z]:[\\/]|file://|(?:^|\s)/(?:home|Users|tmp|mnt|var)/|\b(?:sk-[a-z0-9_-]{12,}|gh[pousr]_[a-z0-9]{12,})|(?:api[_ -]?key|access[_ -]?token|password)\s*[:=])", value):
        raise WorkflowError("invalid_recipe", "Remove machine paths and credentials from this portable task recipe.")
    return value


def validate_alignment(value):
    if not isinstance(value, dict) or set(value) - {"dx", "dy", "scale"}:
        raise WorkflowError("invalid_argument", "alignment accepts only dx, dy and scale.")
    return {"dx": number(value.get("dx", 0), "dx", -4096, 4096),
            "dy": number(value.get("dy", 0), "dy", -4096, 4096),
            "scale": number(value.get("scale", 1), "scale", .8, 1.25)}


def validate_tone(value):
    if not isinstance(value, dict) or set(value) - {"enabled", "strength", "max_shift"}:
        raise WorkflowError("invalid_argument", "tone accepts only enabled, strength and max_shift.")
    enabled = value.get("enabled", False)
    if not isinstance(enabled, bool):
        raise WorkflowError("invalid_argument", "tone.enabled must be boolean.")
    return {"enabled": enabled, "strength": number(value.get("strength", .5), "tone.strength", 0, 1),
            "max_shift": number(value.get("max_shift", 16), "tone.max_shift", 0, 32)}


def validate_recipe(value):
    allowed = {"mode", "scope", "prompt", "protect", "risks", "feather", "opacity", "alignment", "tone"}
    if not isinstance(value, dict) or set(value) - allowed:
        raise WorkflowError("invalid_recipe", "Recipes accept task intent and bounded blend parameters only; machine paths, keys and model configuration belong to model settings.")
    if value.get("mode") not in ("natural", "highp") or value.get("scope") not in ("local", "whole"):
        raise WorkflowError("invalid_recipe", "Recipe mode must be natural/highp and scope local/whole.")
    prompt = text(value.get("prompt"), "prompt")
    protect = value.get("protect", [])
    risks = value.get("risks", [])
    if not isinstance(protect, list) or len(protect) > 32 or not isinstance(risks, list) or len(risks) > 32:
        raise WorkflowError("invalid_recipe", "Recipes allow at most 32 protection items and 32 risks.")
    protection = [text(item, "protection item", 500) for item in protect]
    risk_items = []
    for item in risks:
        if not isinstance(item, dict) or set(item) != {"id", "label"}:
            raise WorkflowError("invalid_recipe", "Each risk requires exactly id and label.")
        entry = {"id": recipe_id(item["id"]), "label": text(item["label"], "risk label", 500)}
        if any(other["id"] == entry["id"] for other in risk_items):
            raise WorkflowError("invalid_recipe", "Risk identifiers must be unique.")
        risk_items.append(entry)
    # Catch accidental configuration pasted into free text as well as structured fields.
    joined = "\n".join([prompt, *protection, *(item["label"] for item in risk_items)])
    portable_text(joined)
    return {"mode": value["mode"], "scope": value["scope"], "prompt": prompt, "protect": protection,
            "risks": risk_items, "feather": number(value.get("feather", 0), "feather", 0, 256),
            "opacity": number(value.get("opacity", 1), "opacity", 0, 1),
            "alignment": validate_alignment(value.get("alignment", {})), "tone": validate_tone(value.get("tone", {}))}


def list_presets(custom):
    return copy.deepcopy(BUILTINS + custom)
