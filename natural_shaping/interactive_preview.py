"""Disposable latest-wins thumbnails; never a version or review artifact."""

import copy
from contextlib import contextmanager, ExitStack
import inspect
import json
import math
import marshal
from pathlib import Path
import re
import sys
import time
import uuid

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageMath

from . import __version__
from .errors import WorkflowError
from .finishing import _cpu_filter, _resize_image, _zones
from .images import load_image, png_bytes
from .lighting import _smoothstep, _zone_weight
from .quality import _rect
from .retouch import _parameters, _tone
from .storage import atomic_json, digest, file_digest, project_lock, verify_asset, write_new


OPERATIONS = {"fast_preview", "fast_preview_status", "fast_preview_clear"}
CACHE_FOLDER = ".interactive-preview"
MAX_CACHE_BYTES = 64 * 1024 * 1024
MAX_CACHE_ENTRIES = 64
MAX_SESSIONS = 16
MAX_FILTER_PIXELS = 2_000_000
ALGORITHM = "interactive-native-algorithms-v1"


@contextmanager
def _lock(root):
    # Registration and publishing are brief. Retry their genuine OS lock
    # contention; expensive pixel computation is never inside this lock.
    deadline = time.perf_counter()+2
    while True:
        stack = ExitStack()
        try:
            stack.enter_context(project_lock(root))
            break
        except WorkflowError as error:
            stack.close()
            if error.code != "project_busy" or time.perf_counter() >= deadline:
                raise
            time.sleep(.005)
    with stack:
        yield


def dispatch(request):
    from .project import Project
    request = dict(request)
    op, project = request.pop("op", None), request.pop("project", None)
    if op not in OPERATIONS:
        raise WorkflowError("unknown_operation", "Unknown disposable-preview operation.")
    if not isinstance(project, str) or not project.strip():
        raise WorkflowError("invalid_request", "Supply the project directory in 'project'.")
    method = getattr(InteractivePreview(Project(project)), op)
    try:
        inspect.signature(method).bind(**request)
    except TypeError as error:
        raise WorkflowError("invalid_argument", str(error))
    return method(**request)


def _session(value):
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,80}", value):
        raise WorkflowError("invalid_argument", "session_id must be 1 to 80 letters, digits, underscores or hyphens.")
    return value


def _revision(value):
    if isinstance(value, bool) or not isinstance(value, int) or not 1 <= value <= 2**53-1:
        raise WorkflowError("invalid_argument", "revision must be a positive monotonic integer.")
    return value


def _parameters_for(kind, value, size):
    if not isinstance(kind, str) or kind not in {"tone", "finishing"}:
        raise WorkflowError("invalid_argument", "Fast preview supports tone or finishing.")
    allowed = {"adjustments", "mask_id", "crop_rect"} if kind == "tone" else {"zones", "mask_id", "crop_rect"}
    if not isinstance(value, dict) or set(value) - allowed:
        raise WorkflowError("invalid_argument", "Unknown fast-preview parameter; do not supply model credentials or execution paths.")
    mask_id = value.get("mask_id")
    if mask_id is not None and (not isinstance(mask_id, str) or not mask_id):
        raise WorkflowError("invalid_argument", "mask_id must identify a saved native responsibility mask.")
    result = {"mask_id": mask_id, "crop_rect": _rect(value.get("crop_rect", [0, 0, *size]), size)}
    if kind == "tone":
        result["adjustments"] = _parameters(value.get("adjustments"))
    else:
        result["zones"] = _zones(value.get("zones", []), size)
    return result


def _index(root):
    path = _folder(root) / "index.json"
    if path.is_symlink():
        raise WorkflowError("preview_cache_invalid", "Disposable preview index cannot be a symbolic link.")
    if not path.exists():
        return {"format": 1, "sessions": {}, "entries": {}}
    try:
        value = json.loads(path.read_text("utf-8"))
    except (ValueError, OSError) as error:
        raise WorkflowError("preview_cache_invalid", "Disposable preview index is unreadable; clear the preview cache.") from error
    if (not isinstance(value, dict) or value.get("format") != 1 or not isinstance(value.get("sessions"), dict)
            or not isinstance(value.get("entries"), dict) or len(value["sessions"]) > MAX_SESSIONS
            or len(value["entries"]) > MAX_CACHE_ENTRIES):
        raise WorkflowError("preview_cache_invalid", "Disposable preview index is invalid; clear the preview cache.")
    return value


def _save(root, value):
    path = _folder(root) / "index.json"
    if path.is_symlink():
        raise WorkflowError("preview_cache_invalid", "Disposable preview index cannot be a symbolic link.")
    path.parent.mkdir(exist_ok=True)
    atomic_json(path, value)


def _folder(root):
    path = Path(root).resolve() / CACHE_FOLDER
    if path.is_symlink() or (path.exists() and not path.is_dir()) or path.resolve() != path:
        raise WorkflowError("preview_cache_invalid", "Disposable preview storage must be its own real project directory.")
    return path


def _cache_path(root, key):
    if not isinstance(key, str) or not re.fullmatch(r"[a-f0-9]{64}", key):
        raise WorkflowError("preview_cache_invalid", "Invalid disposable preview cache key.")
    path = _folder(root) / (key + ".png")
    if path.is_symlink() or path.resolve().parent != _folder(root):
        raise WorkflowError("preview_cache_invalid", "A disposable preview cannot link to another file.")
    return path


def _entry(root, index, key):
    entry = index["entries"].get(key)
    if not isinstance(entry, dict):
        return None
    path = _cache_path(root, key)
    if not path.is_file() or file_digest(path) != entry.get("sha256"):
        return None
    return entry


def _trim(root, index):
    ordered = sorted(index["entries"], key=lambda key: index["entries"][key].get("used", 0))
    total = sum(entry.get("bytes", 0) for entry in index["entries"].values())
    while ordered and (len(index["entries"]) > MAX_CACHE_ENTRIES or total > MAX_CACHE_BYTES):
        key = ordered.pop(0)
        total -= index["entries"].pop(key).get("bytes", 0)
        _cache_path(root, key).unlink(missing_ok=True)
    # Recover from a process killed after writing a PNG but before publishing
    # its index. Only this module's exact hash-named files are candidates.
    folder = _folder(root)
    if folder.exists():
        for item in folder.iterdir():
            if re.fullmatch(r"[a-f0-9]{64}\.png", item.name) and item.stem not in index["entries"]:
                _cache_path(root, item.stem).unlink(missing_ok=True)


def _algorithm_fingerprint():
    # Hash only known local algorithm modules. No user configuration, prompt,
    # key, provider object, or arbitrary supplied filename enters this key.
    files = [Path(__file__), Path(inspect.getfile(_tone)), Path(inspect.getfile(_cpu_filter)), Path(inspect.getfile(_zone_weight))]
    fingerprints = [{"source":_source_digest(path),"frozen_code":_FROZEN_MODULE_FINGERPRINTS[name]}
                    for path,name in zip(files,(__name__,_tone.__module__,_cpu_filter.__module__,_zone_weight.__module__))]
    return digest(json.dumps({"core": __version__, "backend": "pillow-" + Image.__version__,
                              "algorithm": ALGORITHM, "code": fingerprints}, sort_keys=True).encode())


def _source_digest(path):
    return file_digest(path) if path.is_file() else None


def _module_code_digest(module):
    """Marshal includes nested code and constants when .py files are absent.

    Freeze at import before test/UI instrumentation wraps public functions.
    A same-version rebuilt executable still gets different pixel-code keys.
    """
    functions=[]
    for name,value in sorted(vars(module).items()):
        if getattr(value,"__module__",None)!=module.__name__:
            continue
        if inspect.isfunction(value):
            functions.append((name,value.__code__,value.__defaults__,value.__kwdefaults__))
        elif inspect.isclass(value):
            for child,method in sorted(vars(value).items()):
                method=method.__func__ if isinstance(method,(staticmethod,classmethod)) else method
                if inspect.isfunction(method):
                    functions.append((name+"."+child,method.__code__,method.__defaults__,method.__kwdefaults__))
    constants=[]
    for name,value in sorted(vars(module).items()):
        if name.isupper() and isinstance(value,(str,int,float,bool,list,tuple,dict,set,type(None))):
            try:
                marshal.dumps(value)
            except (ValueError,TypeError):
                continue
            constants.append((name,value))
    return digest(marshal.dumps((functions,constants)))


def _snapshot(project, expected_version, kind, value, max_edge):
    project._reload()
    project._expect(expected_version)
    project._integrity()
    project._confirmed_plan()
    source = copy.deepcopy(project._version())
    size = [source["image"]["width"], source["image"]["height"]]
    parameters = _parameters_for(kind, value, size)
    image_path = str(verify_asset(project.root, source["image"]))
    mask = None
    if parameters["mask_id"]:
        record = project._find("quality_masks", parameters["mask_id"])
        project._verify_record("quality_masks", record)
        job = project._find("jobs", record["job_id"])
        project._verify_record("jobs", job)
        if (record["base_version"] != expected_version or record["base_sha256"] != source["image"]["sha256"]
                or job["base_version"] != expected_version or job["base_sha256"] != record["base_sha256"]):
            raise WorkflowError("stale_mask", "The preview mask must belong to its exact native source.")
        mask = {}
        for name, asset in (("mask", record["mask"]), ("protection", record["protection"]), ("default", job["default_mask"])):
            mask[name] = {"path": str(verify_asset(project.root, asset)), "sha256": asset["sha256"]}
    protected = []
    if kind == "finishing":
        from .treatment import Treatment
        workflow = Treatment(project)
        ancestors, cursor = set(), source
        while cursor:
            if cursor["id"] in ancestors:
                raise WorkflowError("integrity_error", "Version lineage contains a cycle.")
            ancestors.add(cursor["id"])
            project._integrity(cursor)
            cursor = project._version(cursor["parent_id"]) if cursor["parent_id"] else None
        for item in reversed(project.data.get("treatments", [])):
            if item["source_version"] in ancestors:
                treatment = workflow._treatment(item["id"])
                workflow._confirmation(treatment, required=True)
                if treatment["native_size"] != size:
                    raise WorkflowError("frame_changed", "Preview protection must be located on the current canvas.")
                protected = [copy.deepcopy(region) for objective in treatment["objectives"] for region in objective["protect"]]
                break
    rect = parameters["crop_rect"]
    scale = min(1, max_edge / max(rect[2:]))
    output_size = [max(1, round(rect[2] * scale)), max(1, round(rect[3] * scale))]
    snapshot = {"source_version": expected_version, "source_sha256": source["image"]["sha256"],
                "source_size": size, "icc_sha256": source["image"].get("icc_sha256"),
                "source_path": image_path, "mask": mask, "protected": protected,
                "kind": kind, "parameters": parameters, "size": output_size,
                "algorithm": _algorithm_fingerprint()}
    key_data = {key: value for key, value in snapshot.items() if key not in {"source_path", "mask"}}
    key_data["mask"] = {name: item["sha256"] for name, item in mask.items()} if mask else None
    input_key = copy.deepcopy(key_data)
    input_key["parameters"] = {name: parameters[name] for name in ("mask_id","crop_rect")}
    snapshot["input_keys"] = {name: digest(json.dumps({"input":name,**input_key},sort_keys=True,
                               separators=(",",":"),allow_nan=False).encode()) for name in ("base","mask")}
    return snapshot, digest(json.dumps(key_data, sort_keys=True, separators=(",", ":"), allow_nan=False).encode())


def _thumbnail(snapshot):
    cached = snapshot.get("cached_inputs")
    if cached:
        try:
            if all(file_digest(item["path"])==item["sha256"] for item in cached.values()):
                before=load_image(cached["base"]["path"])
                with Image.open(cached["mask"]["path"]) as opened:
                    allowed=opened.convert("L")
                if list(before.size)==snapshot["size"] and allowed.size==before.size:
                    snapshot["input_cache_hit"]=True
                    return before,allowed
        except (OSError,WorkflowError):
            # LRU removal between registration and read is an ordinary miss.
            pass
    base = load_image(snapshot["source_path"])
    allowed = Image.new("L", base.size, 255)
    if snapshot["mask"]:
        data = {}
        for name, item in snapshot["mask"].items():
            if file_digest(item["path"]) != item["sha256"]:
                raise WorkflowError("integrity_error", "The immutable preview mask changed during calculation.")
            with Image.open(item["path"]) as opened:
                data[name] = opened.convert("L")
            if data[name].size != base.size:
                raise WorkflowError("mask_size_mismatch", "Preview mask canvases differ from their native source.")
        allowed = ImageChops.multiply(ImageChops.subtract(data["mask"], data["protection"].point([0] + [255]*255)), data["default"])
    protection = Image.new("L", base.size, 0)
    for region in snapshot["protected"]:
        x, y, width, height = region["rect"]
        ImageDraw.Draw(protection).rectangle((x, y, x+width-1, y+height-1), fill=255)
    allowed = ImageChops.subtract(allowed, protection)
    allowed = ImageChops.multiply(allowed, base.getchannel("A").point([0]*255 + [255]))
    x, y, width, height = snapshot["parameters"]["crop_rect"]
    box = (x, y, x+width, y+height)
    thumbnail = _resize_image(base.crop(box), snapshot["size"], "lanczos", 0)
    thumbnail.info = dict(base.info)
    native_allowed = allowed.crop(box)
    # Float BOX downsampling retains even one-pixel hard freezes. This is a
    # conservative thumbnail footprint, not a resampled full-resolution mask.
    hard = native_allowed.point([255] + [0]*255).convert("F").resize(snapshot["size"], Image.Resampling.BOX)
    hard = ImageMath.lambda_eval(lambda e: (e["a"] > 0)*255, a=hard).convert("L")
    reduced = native_allowed.resize(snapshot["size"], Image.Resampling.BOX)
    reduced = ImageChops.subtract(reduced, hard)
    snapshot["new_inputs"]={"base":png_bytes(thumbnail),"mask":png_bytes(reduced)}
    snapshot["input_cache_hit"]=False
    return thumbnail, reduced


def _finishing_thumbnail(base, allowed, snapshot):
    crop = snapshot["parameters"]["crop_rect"]
    sx, sy = base.width/crop[2], base.height/crop[3]
    totals = [Image.new("F", base.size, 0) for _ in range(3)]
    weights = Image.new("F", base.size, 0)
    work_pixels = 0
    for zone in snapshot["parameters"]["zones"]:
        if not zone["luma"] and not zone["chroma"]:
            continue
        x, y, width, height = zone["rect"]
        left, top = max(x, crop[0]), max(y, crop[1])
        right, bottom = min(x+width, crop[0]+crop[2]), min(y+height, crop[1]+crop[3])
        if right <= left or bottom <= top:
            continue
        px, py = max(0, math.floor((left-crop[0])*sx)), max(0, math.floor((top-crop[1])*sy))
        pr, pb = min(base.width, math.ceil((right-crop[0])*sx)), min(base.height, math.ceil((bottom-crop[1])*sy))
        rectangle = [px, py, pr-px, pb-py]
        box = (px, py, pr, pb)
        feather = zone["feather"] * min(sx, sy)
        # Preserve the original zone's feather even when the selected crop
        # cuts through its middle; a crop edge is not a new zone edge.
        if zone["feather"]:
            horizontal = Image.new("L", (pr-px, 1))
            vertical = Image.new("L", (1, pb-py))
            horizontal.putdata([round(255*_smoothstep(min((p+.5)/sx+crop[0]-.5-x,
                x+width-1-((p+.5)/sx+crop[0]-.5))/zone["feather"])) for p in range(px,pr)])
            vertical.putdata([round(255*_smoothstep(min((p+.5)/sy+crop[1]-.5-y,
                y+height-1-((p+.5)/sy+crop[1]-.5))/zone["feather"])) for p in range(py,pb)])
            zone_weight = ImageChops.darker(horizontal.resize((pr-px,pb-py)), vertical.resize((pr-px,pb-py)))
        else:
            zone_weight = Image.new("L", (pr-px,pb-py), 255)
        weight = ImageChops.multiply(zone_weight, allowed.crop(box))
        if feather:
            weight = ImageChops.darker(weight, weight.filter(ImageFilter.GaussianBlur(feather)))
        if not weight.getbbox():
            continue
        work_pixels += (pr-px)*(pb-py)
        if work_pixels > MAX_FILTER_PIXELS:
            raise WorkflowError("preview_work_budget", "Preview finishing is limited to 2 million visible zone pixels; reduce max_edge or the selected crop.")
        filtered = _cpu_filter(base, rectangle, zone)
        weight = ImageMath.lambda_eval(lambda e: e["w"]/255., w=weight.convert("F"))
        weights.paste(ImageMath.lambda_eval(lambda e: e["a"]+e["w"], a=weights.crop(box), w=weight), (px, py))
        for total, before, after in zip(totals, base.crop(box).convert("RGB").split(), filtered.convert("RGB").split()):
            total.paste(ImageMath.lambda_eval(lambda e: e["a"]+(e["b"]-e["s"])*e["w"],
                a=total.crop(box), b=after.convert("F"), s=before.convert("F"), w=weight), (px, py))
    channels = [ImageMath.lambda_eval(lambda e: e["s"]+e["d"]/e["max"](e["w"],1)+.5,
                s=channel.convert("F"), d=delta, w=weights).convert("L")
                for channel, delta in zip(base.convert("RGB").split(), totals)]
    result = Image.merge("RGB", channels).convert("RGBA")
    result.putalpha(base.getchannel("A"))
    result.info = dict(base.info)
    return result


def _compute(snapshot):
    base, allowed = _thumbnail(snapshot)
    if snapshot["kind"] == "tone":
        result = Image.composite(_tone(base, snapshot["parameters"]["adjustments"]), base, allowed)
        result.info = dict(base.info)
    else:
        result = _finishing_thumbnail(base, allowed, snapshot)
    return png_bytes(result)


def _response(state, revision, status, root=None, entry=None, timing=None, hit=False, source_entry=None):
    ready = status == "ready" and entry is not None
    source_ready = ready and source_entry is not None and bool(state.get("input_base_key"))
    return {"status": status, "session_id": state.get("session_id"), "revision": revision,
            "current_revision": state.get("revision"), "source_version": state.get("source_version"),
            "source_sha256": state.get("source_sha256"), "cache_key": state.get("key"),
            "preview_path": str(_cache_path(root, state["key"])) if ready else None,
            "size": entry.get("size") if ready else None, "preview_sha256": entry.get("sha256") if ready else None,
            "source_preview_path": str(_cache_path(root, state["input_base_key"])) if source_ready else None,
            "source_preview_sha256": source_entry.get("sha256") if source_ready else None,
            "source_preview_key": state["input_base_key"] if source_ready else None,
            "displayable": ready, "cache_hit": hit, "timing": timing or {},
            "disposable": True, "approximate": True, "reviewable": False, "adoptable": False,
            "models_loaded": False, "gpu_used": False}


def _publish(root,index,key,data,size,role):
    path=_cache_path(root,key)
    if path.exists() and file_digest(path)!=digest(data):
        path.unlink()
    write_new(path,data)
    entry={"sha256":digest(data),"bytes":len(data),"size":size,"used":time.time(),"role":role}
    index["entries"][key]=entry
    return entry


class InteractivePreview:
    def __init__(self, project):
        self.project, self.root = project, project.root

    def fast_preview(self, expected_version, kind, parameters, revision, session_id, max_edge=720):
        started = time.perf_counter()
        session_id, revision = _session(session_id), _revision(revision)
        if isinstance(max_edge, bool) or not isinstance(max_edge, int) or not 32 <= max_edge <= 1024:
            raise WorkflowError("invalid_argument", "max_edge must be an integer from 32 to 1024.")
        with _lock(self.root):
            snapshot, key = _snapshot(self.project, expected_version, kind, parameters, max_edge)
            index = _index(self.root)
            _trim(self.root,index)
            previous = index["sessions"].get(session_id)
            if previous and revision < previous["revision"]:
                return _response(previous, revision, "superseded")
            if previous and revision == previous["revision"]:
                if previous["key"] != key:
                    raise WorkflowError("preview_revision_conflict", "Increment revision when preview parameters or source change.")
                if previous["status"] == "pending":
                    return _response(previous, revision, "pending")
            if previous is None and len(index["sessions"]) >= MAX_SESSIONS:
                raise WorkflowError("preview_session_limit", "Close an old disposable-preview session before opening another.")
            state = {"session_id": session_id, "revision": revision, "key": key, "status": "pending", "token": uuid.uuid4().hex,
                     "source_version": expected_version, "source_sha256": snapshot["source_sha256"],
                     "input_base_key": snapshot["input_keys"]["base"]}
            index["sessions"][session_id] = state
            cached = _entry(self.root, index, key)
            if cached:
                cached["used"] = time.time()
                reference = _entry(self.root, index, state["input_base_key"])
                if reference:
                    reference["used"] = time.time()
                    state["status"] = "ready"
                    _save(self.root, index)
                    elapsed = round((time.perf_counter()-started)*1000, 3)
                    return _response(state, revision, "ready", self.root, cached,
                                     {"snapshot_ms": elapsed, "compute_ms": 0, "total_ms": elapsed}, True,
                                     reference)
                # The output may outlive its input thumbnail after eviction or
                # corruption. An explicit preview request rebuilds that input
                # through the same source/crop pipeline instead of returning a
                # permanently reference-less hot-cache hit. Status queries keep
                # the valid output displayable while the reference is missing.
            input_entries={name:_entry(self.root,index,input_key) for name,input_key in snapshot["input_keys"].items()}
            if all(input_entries.values()):
                snapshot["cached_inputs"]={name:{"path":str(_cache_path(self.root,snapshot["input_keys"][name])),
                                                  "sha256":entry["sha256"]} for name,entry in input_entries.items()}
                for entry in input_entries.values():
                    entry["used"]=time.time()
            _save(self.root, index)
        snapshot_ms = (time.perf_counter()-started)*1000
        computation = time.perf_counter()
        try:
            data = _compute(snapshot)
        except Exception:
            with _lock(self.root):
                index = _index(self.root)
                current = index["sessions"].get(session_id)
                if not current or current.get("token") != state["token"]:
                    return _response(current or state,revision,"superseded")
                current["status"] = "failed"
                _save(self.root, index)
            raise
        compute_ms = (time.perf_counter()-computation)*1000
        with _lock(self.root):
            index = _index(self.root)
            current = index["sessions"].get(session_id)
            if not current or current.get("token") != state["token"]:
                return _response(current or state, revision, "superseded")
            self.project._reload()
            source = self.project._version()
            if source["id"] != expected_version or source["image"]["sha256"] != snapshot["source_sha256"]:
                current["status"] = "source_stale"
                _save(self.root, index)
                return _response(current, revision, "source_stale")
            try:
                self.project._integrity(source)
                verify_asset(self.root, source["image"])
            except WorkflowError:
                current["status"]="failed"
                _save(self.root,index)
                raise
            for name,blob in snapshot.get("new_inputs",{}).items():
                _publish(self.root,index,snapshot["input_keys"][name],blob,snapshot["size"],"input")
            entry=_publish(self.root,index,key,data,snapshot["size"],"output")
            current["status"] = "ready"
            _trim(self.root, index)
            _save(self.root, index)
            timing = {"snapshot_ms": round(snapshot_ms, 3), "compute_ms": round(compute_ms, 3),
                      "total_ms": round((time.perf_counter()-started)*1000, 3),
                      "input_cache_hit":snapshot.get("input_cache_hit",False)}
            retained = _entry(self.root, index, key)
            reference = _entry(self.root, index, current["input_base_key"]) if retained else None
            return _response(current, revision, "ready" if retained else "expired", self.root, retained, timing,
                             source_entry=reference)

    def fast_preview_status(self, session_id, expected_version, revision):
        session_id, revision = _session(session_id), _revision(revision)
        with _lock(self.root):
            self.project._reload()
            self.project._integrity()
            index = _index(self.root)
            state = index["sessions"].get(session_id)
            if state is None:
                return _response({"session_id": session_id}, revision, "expired")
            if revision != state["revision"]:
                return _response(state, revision, "superseded")
            source = self.project._version()
            if source["id"] != expected_version or state["source_version"] != expected_version or state["source_sha256"] != source["image"]["sha256"]:
                return _response(state, revision, "source_stale")
            verify_asset(self.root,source["image"])
            cached = _entry(self.root, index, state["key"]) if state["status"] == "ready" else None
            if state["status"] == "ready" and cached is None:
                return _response(state, revision, "expired")
            source_key = state.get("input_base_key")
            reference = _entry(self.root, index, source_key) if cached and source_key else None
            return _response(state, revision, state["status"], self.root, cached, source_entry=reference)

    def fast_preview_clear(self, session_id=None):
        if session_id is not None:
            session_id = _session(session_id)
        with _lock(self.root):
            self.project._reload()
            self.project._integrity()
            if session_id is None:
                # Full clear also repairs a corrupt mutable index. Only this
                # module's exact hash-named PNGs may be removed.
                folder = _folder(self.root)
                deleted = 0
                if folder.exists():
                    for item in folder.iterdir():
                        if re.fullmatch(r"[a-f0-9]{64}\.png", item.name):
                            _cache_path(self.root, item.stem).unlink(missing_ok=True)
                            deleted += 1
                _save(self.root, {"format": 1, "sessions": {}, "entries": {}})
                return {"removed_entries": deleted, "sessions": 0, "versions_changed": False, "cache_bytes": 0}
            else:
                index = _index(self.root)
                index["sessions"].pop(session_id, None)
            retained = {state["key"] for state in index["sessions"].values()}
            deleted = 0
            for key in list(index["entries"]):
                if key not in retained:
                    _cache_path(self.root, key).unlink(missing_ok=True)
                    del index["entries"][key]
                    deleted += 1
            _save(self.root, index)
            return {"removed_entries": deleted, "sessions": len(index["sessions"]), "versions_changed": False,
                    "cache_bytes": sum(entry["bytes"] for entry in index["entries"].values())}


_FROZEN_MODULE_FINGERPRINTS={name:_module_code_digest(sys.modules[name])
                           for name in (__name__,_tone.__module__,_cpu_filter.__module__,_zone_weight.__module__)}
