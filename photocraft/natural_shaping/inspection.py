"""Explicit visual observations on immutable image evidence, never an AI defect certificate."""

import copy
import inspect
import json

from PIL import Image

from .aesthetic_context import aesthetic_profile
from .errors import WorkflowError
from .images import image_asset, load_image
from .presets import portable_text, recipe_id, text
from .quality import Quality, _rect
from .storage import identifier, now, project_lock, verify_asset, write_new


OPERATIONS = {"inspection_guide", "inspection_prepare", "inspection_record", "inspection_status"}
KINDS = {"face", "body", "hand", "cord", "prop", "hair", "floor", "edge", "canvas"}
TAGS = KINDS | {"lighting", "skin", "makeup", "expression", "shape", "expansion", "resize", "background"}
STATES = {"passed", "failed", "not_applicable", "uninspected"}


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    workflow = Inspection(Project(project))
    try:
        method = getattr(workflow, op)
        inspect.signature(method).bind(**request)
        return method(**request)
    except TypeError as exc:
        raise WorkflowError("invalid_argument", str(exc))


def _json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode("utf-8")


def _selection(style, tags):
    if style not in ("natural", "highp"):
        raise WorkflowError("invalid_argument", "Inspection style must be natural or highp.")
    if tags is None:
        tags = []
    if not isinstance(tags, list) or len(tags) > len(TAGS) or any(not isinstance(t, str) or t not in TAGS for t in tags):
        raise WorkflowError("invalid_argument", "Select supported inspection tags only.")
    return style, sorted(set(tags))


def _check(key, label, kind, criteria, region_id=None, views=None):
    return {"id": key, "label": label, "kind": kind, "criteria": criteria,
            "region_id": region_id, "required_views": views or ["whole", "native", "context"]}


def _guide_checks(style, tags):
    checks = [
        _check("global-light", "全图光线、通透与肤色", "whole", [
            "同时观察面部、颈肩、四肢、衣装和场景；避免只提亮脸部。",
            "检查暗红发灰、过粉、肤色与妆容脱节、衣服不亮而脸独亮；保留有来源的光影。"], views=["whole", "native"]),
        _check("global-detail", "轮廓、噪点与累计画质", "whole", [
            "检查人物周围噪点光圈、锐化棱角、模糊块、塑料肤质和多轮生成丢失的细节。",
            "叠图查看完整轮廓，局部查看原尺寸；变化热图只定位变化，不代表改善。"], views=["whole", "native"])]
    selected = set(tags)
    if selected.intersection({"face", "makeup", "expression"}):
        checks += [_check("face-makeup", "五官、妆容与表情联动", "face", [
            "眼妆、睫毛、眉毛和唇妆保留层次；唇色不过艳，也不削成素唇。",
            "表情联看眼睑、眼神、两颊、鼻唇沟与嘴角；保持脸部轴线，避免歪脸。",
            "高P允许按已确认设计加强五官与妆容；自然档保留识别特征。" if style == "highp" else "保留识别特征，并检查整体脸型而非只缩两颊。"])]
    if selected.intersection({"body", "shape"}):
        checks += [_check("body-linkage", "脸颈肩、腰髋与腿部协调", "body", [
            "检查颈长、头身比例、肩颈连接和坐姿受力，腰腹调整与衣装褶皱同步。",
            "腿部视觉长度联看髋、膝、脚与构图；不以单独拉伸替代整体比例判断。"])]
    local = {
        "hand": ("hand-cuff", "手背、手腕、袖口与持物", ["从手指到手背、手腕、前臂和袖口追踪连续性；检查模糊块、额外指节、拼接感。", "花边应有可信遮挡和厚度；检查手指与道具握持、受力。"]),
        "cord": ("cord-topology", "双带连接、张力与透视", ["逐条确认带子数量、附着点和走向；上条牵紧与下条松弛应有区别。", "结合身体转角、肚脐和左右衣装连接点判断，不能按画面左右距离机械对称。"]),
        "prop": ("prop-topology", "道具轴线、结构与补全", ["追踪完整轴线、两端连接、前后面与遮挡顺序；避免球拍弯折、正反面混杂。", "扩图先补足可信结构再回裁到确认画幅；可以自然出框，不强求全貌；核查细管长度和连接比例。"]),
        "hair": ("hair-edge", "杂毛、发量与自然发丝", ["清除抢眼杂毛即可，保留自然碎发、发量和发际线；不要改变眼妆和衣料纹理。", "检查头饰、耳朵、猫耳中间毛束与背景边缘，避免白边、糊边和发丝截断。"]),
        "floor": ("floor-seams", "地板线、纹理、曝光与落地", ["延长板缝检查线条与透视连续；确认回贴处无竖向明暗缝、重复纹理。", "脚、裙摆、阴影与地面的接触可信，清理脏点保留材质。"]),
        "edge": ("edge-seam", "修补边界与两端连接", ["完整追踪修补轮廓及两端连接；检查色差、光圈、噪点、模糊过渡和错位。"]),
        "canvas": ("canvas-frame", "画幅、扩图与输出尺寸", ["对照确认后的画幅、主体比例、道具裁切和像素尺寸；扩图不能使腿显短。", "检查缩放后的睫毛、花边、布纹与细管，不把像素变大视为细节恢复。"])}
    if selected.intersection({"expansion", "resize"}):
        selected.add("canvas")
    for kind, (key, label, criteria) in local.items():
        if kind in selected:
            checks.append(_check(key, label, kind, criteria))
    return checks


def _evidence_public(root, record):
    result = copy.deepcopy(record)
    for item in result["evidence"]:
        for side in ("before", "after"):
            item[side + "_path"] = str(verify_asset(root, item[side]))
    return result


def _verify_pack(project, pack):
    project._verify_record("inspection_packs", pack)
    for key, hash_key in (("version_id", "version_sha256"), ("reference_version", "reference_sha256")):
        version = project._version(pack[key])
        project._integrity(version)
        if version["image"]["sha256"] != pack[hash_key]:
            raise WorkflowError("stale_evidence", "Inspection evidence belongs to different pixels.")
    for item in pack["evidence"]:
        verify_asset(project.root, item["before"])
        verify_asset(project.root, item["after"])
    report = project._find("quality_reports", pack["quality_report_id"])
    project._verify_record("quality_reports", report)
    if (report["version_id"] != pack["version_id"] or report["reference_version"] != pack["reference_version"]
            or report["version_sha256"] != pack["version_sha256"] or report["reference_sha256"] != pack["reference_sha256"]):
        raise WorkflowError("stale_evidence", "The inspection's quality report belongs to another pixel version.")
    if pack.get("geometry"):
        stable = project._version(pack["geometry"]["stable_reference_version"])
        project._integrity(stable)
        if stable["image"]["sha256"] != pack["geometry"]["stable_reference_sha256"]:
            raise WorkflowError("stale_evidence", "The cumulative geometry baseline belongs to different pixels.")
        history = _geometry_history(project, project._version(pack["version_id"]))
        if (not history or history[-1]["parameters"]["source_version"] != stable["id"]
                or [item["id"] for item in history] != pack["geometry"]["operation_versions"]):
            raise WorkflowError("stale_evidence", "The geometry inspection must follow this exact immutable version lineage.")


def _assessment(project, pack):
    states = {item["id"]: {"id": item["id"], "state": "uninspected", "note": "", "evidence_ids": []} for item in pack["checks"]}
    reviews = [record for record in project.data.get("inspection_reviews", []) if record["inspection_id"] == pack["id"]]
    for review in reviews:
        project._verify_record("inspection_reviews", review)
        for item in review["items"]:
            states[item["id"]] = copy.deepcopy(item)
    pending = sum(item["state"] == "uninspected" for item in states.values())
    failed = sum(item["state"] == "failed" for item in states.values())
    passed = sum(item["state"] == "passed" for item in states.values())
    skipped = sum(item["state"] == "not_applicable" for item in states.values())
    return {"status": "failed" if failed else "pending" if pending else "passed",
            "coverage": {"total": len(states), "inspected": passed + failed + skipped, "passed": passed,
                         "failed": failed, "not_applicable": skipped, "uninspected": pending},
            "observations": list(states.values()), "review_count": len(reviews)}


def _native_history(project, version):
    ancestor, seen, result = version, set(), []
    while ancestor:
        if ancestor["id"] in seen:
            raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
        seen.add(ancestor["id"])
        project._integrity(ancestor)
        if ancestor.get("parameters", {}).get("retouch") in ("tone", "heal"):
            result.append(ancestor)
        ancestor = project._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
    return result


def _geometry_history(project, version):
    """Verify every ancestor, including the actual input of each native warp."""
    # Re-rendered stacks replace a contiguous sequence of baked warp outputs.
    # Check the whole parent lineage first, then follow only the active geometry
    # source path so replaced transforms do not inflate context or get applied
    # twice when locating current evidence.
    ancestor, checked = version, set()
    while ancestor:
        if ancestor["id"] in checked:
            raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
        checked.add(ancestor["id"])
        project._integrity(ancestor)
        ancestor = project._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
    ancestor, seen, result = version, set(), []
    while ancestor:
        if ancestor["id"] in seen:
            raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
        seen.add(ancestor["id"])
        project._integrity(ancestor)
        parameters = ancestor.get("parameters", {})
        if parameters.get("operation_geometry") == "render_stack":
            from .render_stack import validate_stack_record
            source = validate_stack_record(project, ancestor)
            result.append(ancestor)
            ancestor = source
            continue
        if parameters.get("operation_geometry") == "warp":
            parent = project._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
            if (not parent or parameters.get("source_version") != parent["id"]
                    or parameters.get("source_sha256") != parent["image"]["sha256"]
                    or parameters.get("source_canvas") != [0, 0, parent["image"]["width"], parent["image"]["height"]]
                    or parameters.get("scope") not in {"face", "body", "scene"}):
                raise WorkflowError("integrity_error", "Geometry source, scope and canvas must match its immutable parent.")
            project._integrity(parent)
            result.append(ancestor)
        ancestor = project._version(ancestor["parent_id"]) if ancestor["parent_id"] else None
    return result


def _union_rect(rects):
    left, top = min(item[0] for item in rects), min(item[1] for item in rects)
    right, bottom = max(item[0] + item[2] for item in rects), max(item[1] + item[3] for item in rects)
    return [left, top, right - left, bottom - top]


def _mapped_from_version(project, target, source_id, rect, size):
    """Follow only declared geometry between a known source and the target."""
    from .geometry import map_rect
    ancestor, steps = target, []
    while ancestor["id"] != source_id:
        if (ancestor["image"]["width"], ancestor["image"]["height"]) != size:
            raise WorkflowError("frame_changed", "Relocate responsibility regions after a canvas change.")
        parameters = ancestor.get("parameters", {})
        if parameters.get("operation_geometry") == "render_stack":
            from .render_stack import validate_stack_record
            source = validate_stack_record(project, ancestor)
            # Regions from the stable source can follow the composed map. A
            # region declared on a replaced intermediate raster has no exact
            # inverse correspondence: the full canvas is the safe review area.
            replaced, found = ancestor, False
            while replaced["id"] != source["id"]:
                if replaced["id"] == source_id:
                    found = True
                    break
                replaced = project._version(replaced["parent_id"])
            if found:
                return [0, 0, *size]
            steps.append(parameters)
            ancestor = source
            continue
        if parameters.get("operation_geometry") == "warp":
            steps.append(parameters)
        if not ancestor["parent_id"]:
            raise WorkflowError("stale_evidence", "A responsibility region must originate from this exact version lineage.")
        ancestor = project._version(ancestor["parent_id"])
    original, mapped = list(rect), list(rect)
    for parameters in reversed(steps):
        mapped = _rect(map_rect(mapped, parameters, size), size)
    return _union_rect([original, mapped])


def _geometry_regions(project, version, history):
    """Map operation-declared context, never infer anatomical landmarks.

    A rectangle is a conservative envelope. Its source and destination envelopes
    are both visible; it is not a registration claim for generated pixels.
    """
    from .geometry import map_rect
    size = (version["image"]["width"], version["image"]["height"])
    grouped, sources = {}, {}
    for index, operation in enumerate(history):
        parameters = operation["parameters"]
        if (operation["image"]["width"], operation["image"]["height"]) != size:
            raise WorkflowError("frame_changed", "Relocate geometry responsibility regions after changing the native canvas.")
        regions = parameters.get("control_regions")
        if not isinstance(regions, list) or not regions:
            raise WorkflowError("integrity_error", "Geometry needs immutable, explicitly located control context.")
        mapped_regions = []
        for region in regions:
            if not isinstance(region, dict) or region.get("kind") not in KINDS:
                raise WorkflowError("integrity_error", "Geometry control region kind is missing or unsupported.")
            source = _rect(region.get("rect"), size)
            mapped = list(source)
            for step in reversed(history[:index + 1]):
                mapped = _rect(map_rect(mapped, step["parameters"], size), size)
            mapped_regions.append((region["kind"], _union_rect([source, mapped]), region.get("id")))
        # The known influence and freeze supports are also compulsory evidence.
        effective = Image.open(verify_asset(project.root, operation["effective_mask"])).convert("L")
        if effective.getbbox():
            x0, y0, x1, y1 = effective.getbbox()
            bounds = [x0, y0, x1 - x0, y1 - y0]
            for step in reversed(history[:index]):
                bounds = _rect(map_rect(bounds, step["parameters"], size), size)
            mapped_regions.append(("edge", bounds, "effective-support"))
        mask_id = parameters.get("mask_id")
        if mask_id:
            mask = project._find("quality_masks", mask_id)
            project._verify_record("quality_masks", mask)
            if mask["base_version"] != parameters["source_version"] or mask["base_sha256"] != parameters["source_sha256"]:
                raise WorkflowError("stale_mask", "Geometry protection belongs to another source version.")
            frozen = Image.open(verify_asset(project.root, mask["protection"])).convert("L")
            if frozen.getbbox():
                x0, y0, x1, y1 = frozen.getbbox()
                bounds = [x0, y0, x1 - x0, y1 - y0]
                for step in reversed(history[:index]):
                    bounds = _rect(map_rect(bounds, step["parameters"], size), size)
                mapped_regions.append(("edge", bounds, "frozen-support"))
        for kind, bounds, source_id in mapped_regions:
            grouped.setdefault(kind, []).append(bounds)
            sources.setdefault(kind, []).append({"operation_version": operation["id"],
                "source_version": parameters["source_version"], "source_sha256": parameters["source_sha256"],
                "source_region": source_id})
    labels = {"face": "整体脸型、假发与颈肩连接", "body": "身形、关节与衣装连接", "hand": "手与持物连接",
              "cord": "衣带走向与连接", "prop": "完整道具轴线与结构", "hair": "假发轮廓与发量",
              "floor": "地板透视、线条与接触", "edge": "形变作用边界与冻结区", "canvas": "画幅与主体比例"}
    return [{"id": "geometry-" + kind, "kind": kind, "label": labels[kind], "rect": _union_rect(rects),
             "origin": "operation_geometry_mapping", "mapping": "conservative_source_and_output_envelope",
             "sources": sources[kind]} for kind, rects in grouped.items()]


def _geometry_checks(regions):
    checks = []
    for region in regions:
        criteria = ["同时看稳定输入、本步输入和当前结果；不是只看拖动点或局部两颊。",
                    "追踪完整受影响轮廓及相邻连接，确认收益可见且未新增压扁、拉长、折痕或失衡。"]
        if region["kind"] == "face":
            criteria += ["联看全脸轴线、下颌、假发、耳颈与肩线；眼唇妆、表情肌肉和本人感保持协调。"]
        elif region["kind"] == "body":
            criteria += ["腰联看胸腰髋与衣料，腿联看髋膝踝、脚与接地；不凭单独拉长判断整体比例。"]
        elif region["kind"] in {"prop", "floor", "cord"}:
            criteria += ["沿完整直线、曲线及两端检查透视、数量、厚度和连接，不能只检查端点未移动。"]
        elif region["kind"] == "edge":
            criteria += ["核对冻结区域及周边过渡，避免保护区像素未改而边界出现折痕、重复纹理或采样污染。"]
        for comparison, prefix in (("stage", "本步"), ("stable", "累计")):
            checks.append({**_check("geometry-" + comparison + ":" + region["id"], prefix + "形变 · " + region["label"],
                                   region["kind"], criteria, region["id"]),
                           "required_comparison": comparison, "allow_not_applicable": False})
    checks.append({**_check("geometry-stable-whole", "稳定基线与累计比例、妆容及画质", "whole", [
        "与首次几何操作前的稳定输入比较整图，检查多轮细微变形累计后的脸型、颈长、头身比例和妆容变化。",
        "检查重复采样造成的细节软化；本步局部通过不能代替累计效果通过。"], views=["whole", "native"]),
        "required_comparison": "stable", "allow_not_applicable": False})
    return checks


def inspect_blockers(project, version):
    """Read-only readiness hook. Legacy untouched projects remain compatible.

    Native finishing versions and their descendants always require inspection;
    existing project versions opt in by preparing their first evidence pack.
    """
    packs = project.data.get("inspection_packs", [])
    native_finishing = bool(_native_history(project, version))
    geometry = bool(_geometry_history(project, version))
    if not packs and not native_finishing and not geometry:
        return []
    matching = [item for item in packs if item["version_id"] == version["id"]]
    if not matching:
        return [{"code": "inspection_required", "message": "Prepare and inspect evidence for this exact version."}]
    pack = matching[-1]
    _verify_pack(project, pack)
    if geometry and not pack.get("geometry"):
        return [{"code": "inspection_geometry_review_required", "message": "Inspect both stage and stable geometry evidence for this exact version."}]
    assessment = _assessment(project, pack)
    if assessment["status"] != "passed":
        return [{"code": "inspection_review_required", "inspection_id": pack["id"],
                 "status": assessment["status"], "coverage": assessment["coverage"]}]
    return []


class Inspection:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def _load(self, expected_version=None):
        self.project._reload()
        if expected_version is not None:
            self.project._expect(expected_version)
        self.project._integrity()
        for key in ("inspection_packs", "inspection_reviews", "quality_reports", "quality_masks", "quality_issues", "quality_presets"):
            self.project.data.setdefault(key, [])

    def _record(self, collection, record):
        write_new(self.root / collection / (record["id"] + ".json"), _json(record))
        self.project.data[collection].append(record)

    def inspection_guide(self, style="natural", tags=None):
        style, tags = _selection(style, tags)
        return {"guide": {"style": style, "tags": tags, "checks": _guide_checks(style, tags),
                          "region_kinds": sorted(KINDS), "tag_choices": sorted(TAGS),
                          "region_coordinates": "explicit native [x,y,width,height]; no automatic landmark detection"}}

    def inspection_prepare(self, version_id, reference_version=None, style="natural", tags=None, regions=None,
                           profile_path=None, expected_version=None, nonportrait_reason=None, profile_read_root=None):
        style, tags = _selection(style, tags)
        if regions is None:
            regions = []
        if not isinstance(regions, list) or len(regions) > 24:
            raise WorkflowError("invalid_argument", "Supply at most 24 explicitly located detail regions.")
        with project_lock(self.root):
            self._load(expected_version)
            version = self.project._version(version_id)
            geometry_history = _geometry_history(self.project, version)
            if geometry_history and reference_version is not None and reference_version != version["parent_id"]:
                raise WorkflowError("geometry_reference_required", "Geometry review compares the immediate input and the fixed pre-geometry baseline; self or unrelated references cannot replace either.")
            reference = self.project._version(reference_version or version["parent_id"] or version["id"])
            self.project._integrity(version)
            self.project._integrity(reference)
            native_history = _native_history(self.project, version)
            size = (version["image"]["width"], version["image"]["height"])
            if size != (reference["image"]["width"], reference["image"]["height"]):
                raise WorkflowError("frame_changed", "Use a confirmed same-canvas reference before preparing an inspection.")
            named, seen = [], set()
            for region in regions:
                if not isinstance(region, dict) or set(region) - {"id", "kind", "label", "rect"} or region.get("kind") not in KINDS:
                    raise WorkflowError("invalid_argument", "Each region requires id, supported kind, label and native rect.")
                key = recipe_id(region.get("id"))
                if key in seen:
                    raise WorkflowError("invalid_argument", "Region ids must be unique.")
                seen.add(key)
                named.append({"id": key, "kind": region["kind"], "label": portable_text(text(region.get("label"), "region label", 200)),
                              "rect": _rect(region.get("rect"), size)})
            geometry_regions = _geometry_regions(self.project, version, geometry_history) if geometry_history else []
            if any(region["id"] in seen for region in geometry_regions):
                raise WorkflowError("invalid_argument", "Geometry responsibility region ids are reserved for immutable operation evidence.")
            named.extend(geometry_regions)
            seen.update(region["id"] for region in geometry_regions)
            stable = None
            if geometry_history:
                stable = self.project._version(geometry_history[-1]["parameters"]["source_version"])
                self.project._integrity(stable)
                if (stable["image"]["width"], stable["image"]["height"]) != size:
                    raise WorkflowError("frame_changed", "Geometry cumulative review needs a reliable same-canvas stable input.")
            if nonportrait_reason is not None:
                nonportrait_reason = portable_text(text(nonportrait_reason, "nonportrait reason", 1500))
                if len(nonportrait_reason) < 8:
                    raise WorkflowError("inspection_observation_required", "Explain why portrait face review is not applicable to this finishing task.")
            if any(item["parameters"]["retouch"] == "tone" for item in native_history) and not any(item["kind"] == "face" for item in named) and not nonportrait_reason:
                raise WorkflowError("inspection_region_required", "Native light/colour finishing requires an explicit face ROI, or a concrete nonportrait_reason for scene-only work.")
            actual_region = None
            for native in native_history:
                if (native["image"]["width"], native["image"]["height"]) != size:
                    continue
                # These are existing operation coordinates and masks, not inferred body landmarks.
                mask = Image.open(verify_asset(self.root, native["effective_mask"])).convert("L")
                bbox = mask.getbbox()
                if bbox is None:
                    continue
                x0, y0, x1, y1 = bbox
                key = "native-edit-" + native["id"]
                if key in seen:
                    raise WorkflowError("invalid_argument", "Region id is reserved for operation evidence.")
                native_rect = [x0, y0, x1 - x0, y1 - y0]
                actual_region = {"id": key, "kind": "edge", "label": "最近一次纹理修复实际范围" if native["parameters"]["retouch"] == "heal" else "最近一次光色调整实际范围",
                                 "rect": _mapped_from_version(self.project, version, native["id"], native_rect, size) if geometry_history else native_rect,
                                 "origin": "operation_effective_mask", "operation_version": native["id"]}
                named.append(actual_region)
                break
            if len(named) > 24:
                raise WorkflowError("invalid_argument", "Keep at most 24 total detail regions, including compulsory operation context.")
            effective_tags = sorted(set(tags) | {region["kind"] for region in named})
            context = aesthetic_profile(profile_path, style, effective_tags, profile_read_root)
            templates = _guide_checks(style, effective_tags)
            checks = []
            for template in templates:
                if template["kind"] == "whole":
                    checks.append({**template, **({"allow_not_applicable": False, "required_comparison": "stage"} if geometry_history else {})})
                else:
                    matching = [region for region in named if region["kind"] == template["kind"]]
                    if not matching:
                        raise WorkflowError("inspection_region_required", "Locate a native " + template["kind"] + " region for the selected check.")
                    for region in matching:
                        checks.append({**template, "id": template["id"] + ":" + region["id"], "region_id": region["id"],
                                       "label": template["label"] + " · " + region["label"],
                                       "allow_not_applicable": region.get("origin") not in {"operation_effective_mask", "operation_geometry_mapping"},
                                       **({"required_comparison": "stage"} if geometry_history else {})})
            if geometry_history:
                checks.extend(_geometry_checks(geometry_regions))
            before = load_image(verify_asset(self.root, reference["image"]))
            after = load_image(verify_asset(self.root, version["image"]))
            quality = Quality(self.project)
            report = quality._make_report(version, reference, [region["rect"] for region in named] or None)
            evidence = []

            def add(view, rect, region_id=None, comparison="stage", reference_image=None):
                x, y, width, height = rect
                pair = []
                for image in (reference_image if reference_image is not None else before, after):
                    cropped = image.crop((x, y, x + width, y + height))
                    if view == "whole" and cropped.height > 720:
                        cropped = cropped.resize((max(1, round(cropped.width * 720 / cropped.height)), 720), Image.Resampling.LANCZOS)
                    pair.append(image_asset(self.root, cropped))
                evidence.append({"id": identifier("evidence"), "view": view, "kind": "paired_image", "region_id": region_id,
                                 "rect": list(rect), "native_size": [width, height], "display_size": [pair[0]["width"], pair[0]["height"]],
                                 "before": pair[0], "after": pair[1], "comparison": comparison})

            add("whole", [0, 0, *size])
            # A real difference crop is a locating aid, never a semantic face/body detector.
            default_rect = report["crops"][0]["rect"]
            add("native", default_rect)
            for region in named:
                add("native", region["rect"], region["id"])
                x, y, width, height = region["rect"]
                pad = max(16, round(max(width, height) * .25))
                left, top = max(0, x - pad), max(0, y - pad)
                right, bottom = min(size[0], x + width + pad), min(size[1], y + height + pad)
                add("context", [left, top, right - left, bottom - top], region["id"])
            if stable is not None:
                stable_image = load_image(verify_asset(self.root, stable["image"]))
                add("whole", [0, 0, *size], comparison="stable", reference_image=stable_image)
                add("native", default_rect, comparison="stable", reference_image=stable_image)
                for region in geometry_regions:
                    add("native", region["rect"], region["id"], "stable", stable_image)
                    x, y, width, height = region["rect"]
                    pad = max(16, round(max(width, height) * .25))
                    left, top = max(0, x - pad), max(0, y - pad)
                    right, bottom = min(size[0], x + width + pad), min(size[1], y + height + pad)
                    add("context", [left, top, right - left, bottom - top], region["id"], "stable", stable_image)
            pack = {"id": identifier("inspection"), "created_at": now(), "version_id": version_id,
                    "reference_version": reference["id"], "version_sha256": version["image"]["sha256"],
                    "reference_sha256": reference["image"]["sha256"], "source_sha256": self.project.data["source"]["sha256"],
                    "native_size": list(size), "style": style, "tags": effective_tags, "regions": named,
                    "checks": checks, "evidence": evidence, "quality_report_id": report["id"], "aesthetic_context": context,
                    "nonportrait_reason": nonportrait_reason,
                    "automatic_semantic_detection": False, "training_authorization": "not_authorized"}
            if stable is not None:
                pack["geometry"] = {"operation_versions": [item["id"] for item in geometry_history],
                    "stage_reference_version": reference["id"], "stage_reference_sha256": reference["image"]["sha256"],
                    "stable_reference_version": stable["id"], "stable_reference_sha256": stable["image"]["sha256"],
                    "region_mapping": "conservative_source_and_output_envelope", "automatic_landmarks": False}
            self._record("inspection_packs", pack)
            Quality(self.project)._invalidate(version, "A new version-bound inspection needs recorded visual observations.")
            self.project._event("inspection_prepared", inspection_id=pack["id"], version_id=version_id)
            self.project._save()
            return {"inspection": {**_evidence_public(self.root, pack), **_assessment(self.project, pack)}}

    def inspection_record(self, inspection_id, expected_version, items, reviewer, observed_assets):
        reviewer = portable_text(text(reviewer, "reviewer", 120))
        if not isinstance(items, list) or not 1 <= len(items) <= 100 or not isinstance(observed_assets, list) or len(observed_assets) > 100:
            raise WorkflowError("invalid_argument", "Record 1-100 observations and a bounded list of viewed evidence ids.")
        if any(not isinstance(item, str) for item in observed_assets):
            raise WorkflowError("invalid_argument", "observed_assets contains evidence ids from this inspection only.")
        with project_lock(self.root):
            self._load(expected_version)
            pack = self.project._find("inspection_packs", inspection_id)
            _verify_pack(self.project, pack)
            version = self.project._version(pack["version_id"])
            # Current-master optimism is separate from exact target evidence: staged versions are inspectable.
            evidence = {item["id"]: item for item in pack["evidence"]}
            if set(observed_assets) - set(evidence):
                raise WorkflowError("stale_evidence", "Viewed evidence must belong to this inspection pack.")
            checks = {item["id"]: item for item in pack["checks"]}
            normalized, seen = [], set()
            for item in items:
                if not isinstance(item, dict) or set(item) - {"id", "state", "note", "evidence_ids"}:
                    raise WorkflowError("invalid_argument", "Observation accepts id, state, note and evidence_ids only.")
                key, state = item.get("id"), item.get("state")
                if key not in checks or key in seen or state not in STATES:
                    raise WorkflowError("invalid_argument", "Observation ids must be unique checks and states supported.")
                seen.add(key)
                note = item.get("note", "")
                if not isinstance(note, str) or len(note) > 4000:
                    raise WorkflowError("invalid_argument", "Observation notes must be short text.")
                note = portable_text(note.strip())
                if state != "uninspected" and (len(note) < 8 or note.casefold() in {"looks good", "all passed", "everything ok"}):
                    raise WorkflowError("inspection_observation_required", "Record a concrete observation or applicability reason, not a pass checkbox.")
                ids = item.get("evidence_ids", [])
                if not isinstance(ids, list) or any(not isinstance(key, str) for key in ids) or set(ids) - set(observed_assets):
                    raise WorkflowError("inspection_evidence_required", "Observation evidence must be explicitly viewed assets from this pack.")
                check = checks[key]
                if state == "not_applicable" and check.get("allow_not_applicable") is False:
                    raise WorkflowError("inspection_observation_required", "Inspect the known edit rectangle; actual operation evidence cannot be skipped as not applicable.")
                comparison = check.get("required_comparison", "stage")
                usable = [evidence[entry] for entry in ids
                          if evidence[entry].get("comparison", "stage") == comparison
                          and (evidence[entry]["region_id"] == check["region_id"] or evidence[entry]["view"] == "whole")]
                if state in ("passed", "failed") and set(check["required_views"]) - {entry["view"] for entry in usable}:
                    raise WorkflowError("inspection_evidence_required", "Inspect the whole image, native detail and region context required by this check.")
                normalized.append({"id": key, "state": state, "note": note, "evidence_ids": list(dict.fromkeys(ids))})
            review = {"id": identifier("inspection-review"), "inspection_id": inspection_id,
                      "version_id": version["id"], "version_sha256": version["image"]["sha256"], "created_at": now(),
                      "reviewer": reviewer, "observed_assets": list(dict.fromkeys(observed_assets)), "items": normalized}
            issue_ids = []
            for observation in normalized:
                if observation["state"] != "failed":
                    continue
                check = checks[observation["id"]]
                region = next((entry for entry in pack["regions"] if entry["id"] == check["region_id"]), None)
                rect = region["rect"] if region else [0, 0, *pack["native_size"]]
                existing = next((entry for entry in self.project.data["quality_issues"] if entry.get("inspection_check") == check["id"]
                                 and entry["version_id"] == version["id"] and entry["state"] == "open"), None)
                if existing:
                    issue_ids.append(existing["id"])
                    continue
                x, y, width, height = rect
                image = load_image(verify_asset(self.root, version["image"]))
                issue = {"id": identifier("issue"), "version_id": version["id"], "version_sha256": version["image"]["sha256"],
                         "rect": rect, "label": check["label"], "notes": observation["note"], "state": "open", "created_at": now(),
                         "evidence_report_id": pack["quality_report_id"], "evidence": image_asset(self.root, image.crop((x, y, x + width, y + height))),
                         "repair_jobs": [], "inspection_id": inspection_id, "inspection_check": check["id"]}
                self.project.data["quality_issues"].append(issue)
                version["risks"].append({"id": issue["id"], "label": issue["label"], "state": "pending", "at": now()})
                issue_ids.append(issue["id"])
            review["issue_ids"] = issue_ids
            self._record("inspection_reviews", review)
            Quality(self.project)._invalidate(version, "Inspection observations changed; complete this version's visual and user review separately.")
            self.project._event("inspection_observations_recorded", inspection_id=inspection_id, review_id=review["id"])
            self.project._save()
            return {"inspection": {**_evidence_public(self.root, pack), **_assessment(self.project, pack)},
                    "review": copy.deepcopy(review), "issue_ids": issue_ids,
                    "user_acceptance": "pending", "training_authorized": False}

    def inspection_status(self, version_id=None):
        with project_lock(self.root):
            self._load()
            version = self.project._version(version_id)
            selected = [pack for pack in self.project.data["inspection_packs"] if version_id is None or pack["version_id"] == version_id]
            packs = []
            for pack in selected:
                _verify_pack(self.project, pack)
                packs.append({**_evidence_public(self.root, pack), **_assessment(self.project, pack),
                              "is_current_version": pack["version_id"] == self.project.data["current_version"]})
            findings = [copy.deepcopy(issue) for issue in self.project.data["quality_issues"] if issue.get("inspection_id")
                        and (version_id is None or issue["version_id"] == version_id)]
            return {"inspections": packs, "findings": findings, "blockers": inspect_blockers(self.project, version),
                    "current_version": self.project.data["current_version"], "inspection_enabled": bool(self.project.data["inspection_packs"])}
