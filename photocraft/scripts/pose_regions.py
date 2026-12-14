"""Optional local pose guidance for the editable region importer. No model downloads."""
import argparse
import json
import math
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from natural_shaping.pixel_review import checked_image
from natural_shaping.region_assist import _regions
from natural_shaping.storage import file_digest

GROUPS = [
    ("face", "face", (0, 2, 5, 9, 10)), ("lip_seam", "mouth", (9, 10)),
    ("shoulder", "shoulders", (11, 12)), ("torso", "torso", (11, 12, 23, 24)),
    ("waist_hip", "hips", (23, 24))
]
for side, shift in (("left", 0), ("right", 1)):
    GROUPS.append(("eye", side+"-eye", tuple(i+3*shift for i in [1, 2, 3])))
    for role, points in [("forearm", (13,15)), ("hand", (15,17,19)), ("thigh", (23,25)),
                         ("calf", (25,27)), ("foot", (27,29,31))]:
        GROUPS.append((role, side+"-"+role, tuple(i+shift for i in points)))


def suggestions(poses, size, threshold=.7):
    w, h = size
    regions = []
    def rect(x0, y0, x1, y1, margin):
        x, y = max(0, x0-margin), max(0, y0-margin)
        return [x, y, min(w, x1+margin+1)-x, min(h, y1+margin+1)-y]
    for index, pose in enumerate(poses):
        points = {}
        for i, pt in enumerate(pose):
            confidence = min(pt.visibility or 0, pt.presence or 0)
            if (not (math.isfinite(confidence) and threshold <= confidence <= 1)
                    or not (0 <= pt.x < 1 and 0 <= pt.y < 1)):
                continue
            points[i] = (round(pt.x*(w-1)), round(pt.y*(h-1)), confidence)
        for role, key, ids in GROUPS:
            if not all(i in points for i in ids):
                continue
            xs, ys, values = zip(*(points[i] for i in ids))
            x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
            span = max(x1-x0, y1-y0)
            if span < 3:
                continue
            # A near-profile view can put both ends on top of each other,
            # even when landmark visibility scores are high.
            if role in ("shoulder", "waist_hip") and all(i in points for i in (11, 12, 23, 24)):
                torso = max(math.dist(points[i][:2], points[i+12][:2]) for i in (11, 12))
                if span < torso*.16:
                    continue
            margin = max(4, round(span*(.45 if role in ("face", "eye", "lip_seam") else .18)))
            label = f"person-{index+1}-{key}"
            regions.append(dict(id=label, label=label, role=role, confidence=min(values),
                                rect=rect(x0, y0, x1, y1, margin),
                                context_rect=rect(x0, y0, x1, y1, margin*3),
                                anchors=[dict(id=f"pose-{i}", label=f"pose-{i}",
                                              point=list(points[i][:2])) for i in ids]))
    return _regions(regions, size) if regions else []


def _facial_detail(mp, data, model, regions, threshold):
    """Look for one face near the pose, avoiding transfer from bystanders."""
    seed = next((r for r in regions if r["role"] == "face"), None)
    if not seed:
        return regions
    x, y, w, h = seed["rect"]
    height, width = data.shape[:2]
    pad = max(w, h)
    left, top = max(0, x-pad), max(0, y-pad)
    cropped = data[top:y+h+pad, left:x+w+pad].copy()
    ch, cw = cropped.shape[:2]
    options = mp.tasks.vision.FaceLandmarkerOptions(
        base_options=mp.tasks.BaseOptions(model_asset_buffer=model.read_bytes(),
                                          delegate=mp.tasks.BaseOptions.Delegate.CPU),
        min_face_detection_confidence=threshold, min_face_presence_confidence=threshold,
        running_mode=mp.tasks.vision.RunningMode.IMAGE, num_faces=1)
    with mp.tasks.vision.FaceLandmarker.create_from_options(options) as detector:
        result = detector.detect(mp.Image(image_format=mp.ImageFormat.SRGB, data=cropped))
    if not result.face_landmarks:
        return regions
    pts = result.face_landmarks[0]
    curves = mp.tasks.vision.FaceLandmarksConnections
    candidates = []
    for role, name in (("face", "FACE_OVAL"), ("eye", "LEFT_EYE"), ("eye", "RIGHT_EYE"),
                       ("lip_seam", "LIPS"), ("iris", "LEFT_IRIS"), ("iris", "RIGHT_IRIS")):
        edges = getattr(curves, "FACE_LANDMARKS_"+name, [])
        ids = sorted({i for e in edges for i in (e.start, e.end)})
        if not ids or any(i >= len(pts) or not (0 <= pts[i].x < 1 and 0 <= pts[i].y < 1) for i in ids):
            continue
        points = {i: [left+round(pts[i].x*(cw-1)), top+round(pts[i].y*(ch-1))] for i in ids}
        xs, ys = zip(*points.values())
        if min(max(xs)-min(xs), max(ys)-min(ys)) < 2:
            continue
        if role == "face" and not (x <= (min(xs)+max(xs))/2 < x+w and y <= (min(ys)+max(ys))/2 < y+h):
            return regions
        def bounds(m):
            x0, y0 = max(0, min(xs)-m), max(0, min(ys)-m)
            return [x0, y0, min(width, max(xs)+1+m)-x0, min(height, max(ys)+1+m)-y0]
        label = "face-"+name.lower().replace("_", "-")
        # No per-point confidence is returned by this model.
        candidates.append(dict(id=label, label=label, role=role, rect=bounds(2),
                               context_rect=bounds(max(8, pad//2)),
                               anchors=[dict(id=f"mesh-{i}", label=f"mesh-{i}", point=points[i])
                                        for i in ids[::math.ceil(len(ids)/32)]]))
    if not any(r["role"] == "face" for r in candidates):
        return regions
    combined = [r for r in regions if r["role"] not in ("face", "eye", "lip_seam")] + candidates
    return _regions(combined, (width, height))


def detect(source, model, threshold=.7, face_model=None):
    import mediapipe as mp
    import numpy as np
    image, sha = checked_image(source)
    options = mp.tasks.vision.PoseLandmarkerOptions(
        base_options=mp.tasks.BaseOptions(model_asset_buffer=model.read_bytes(),
                                          delegate=mp.tasks.BaseOptions.Delegate.CPU),
        running_mode=mp.tasks.vision.RunningMode.IMAGE, num_poses=1)
    with mp.tasks.vision.PoseLandmarker.create_from_options(options) as detector:
        data = np.asarray(image.convert("RGB")).copy()
        result = detector.detect(mp.Image(image_format=mp.ImageFormat.SRGB, data=data))
        regions = suggestions(result.pose_landmarks, image.size, threshold)
    if face_model is not None:
        regions = _facial_detail(mp, data, face_model, regions, threshold)
    for region in regions:
        if region.get("confidence") is None:
            region.pop("confidence", None)
    return dict(source_sha256=sha, coordinate_size=list(image.size), provider="external", regions=regions)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="canonical project image, absolute path")
    parser.add_argument("model", type=Path, help="existing local MediaPipe pose .task")
    parser.add_argument("--threshold", type=float, default=.7)
    parser.add_argument("--face-model", type=Path, help="local MediaPipe face .task for details near the pose")
    parser.add_argument("--project", type=Path)
    parser.add_argument("--version")
    args = parser.parse_args()
    if bool(args.project) != bool(args.version) or not .5 <= args.threshold <= 1:
        parser.error("Supply both project and version or neither. Threshold range is 0.5 to 1.")
    payload = detect(args.source, args.model, args.threshold, args.face_model)
    if args.project and payload["regions"]:
        from natural_shaping.__main__ import dispatch
        payload = dispatch(dict(op="region_assist_import", project=str(args.project),
                                expected_version=args.version, **payload))
    print(json.dumps(dict(model_sha256=file_digest(args.model), guidance_only=True,
                          face_model_sha256=file_digest(args.face_model) if args.face_model else None, result=payload),
                     ensure_ascii=False))


if __name__ == "__main__":
    main()
