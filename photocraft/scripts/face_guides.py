"""Create editable native landmarks from one explicitly selected face. Local CPU only."""
import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from natural_shaping.face_warp import _frame, GUIDES
from natural_shaping.highp import _write
from natural_shaping.pixel_review import checked_file, checked_image


def detect(source, model, rect):
    import numpy as np
    import mediapipe as mp
    image, sha = checked_image(source)
    path, model_hash = checked_file(model)
    x, y, r, b = rect
    if not (0 <= x < r <= image.width and 0 <= y < b <= image.height):
        raise ValueError("Choose one complete face and some surrounding margin inside the photo.")
    crop = np.array(image.crop(rect).convert("RGB"))
    options = mp.tasks.vision.FaceLandmarkerOptions(
        base_options=mp.tasks.BaseOptions(model_asset_buffer=path.read_bytes(),
                                          delegate=mp.tasks.BaseOptions.Delegate.CPU),
        running_mode=mp.tasks.vision.RunningMode.IMAGE,
        output_facial_transformation_matrixes=True,
        output_face_blendshapes=True,
        min_face_detection_confidence=.55, num_faces=2)
    checked_file(model, model_hash)
    with mp.tasks.vision.FaceLandmarker.create_from_options(options) as detector:
        result = detector.detect(mp.Image(image_format=mp.ImageFormat.SRGB, data=crop))
        faces = result.face_landmarks
    if len(faces) != 1:
        raise ValueError("Expected one visible face. Adjust the box or review manually.")
    points = [[round(p.x*(r-x)+x, 4), round(p.y*(b-y)+y, 4)] for p in faces[0]]
    _frame(np, points, image.size)
    checked_file(source, sha)
    row = dict(source_sha256=sha, model_sha256=model_hash, size=list(image.size), rect=list(rect),
               points=points, used_indices=list(GUIDES), review_required=True)
    if result.facial_transformation_matrixes and result.face_blendshapes:
        # The detector uses camera coordinates. Store the rotation alone,
        # dropping translation and uniform scale from the cropped view.
        linear = np.asarray(result.facial_transformation_matrixes[0], dtype=float)[:3,:3]
        if np.isfinite(linear).all() and np.linalg.det(linear) > 1.e-6:
            u, _, vt = np.linalg.svd(linear)
            row["face_model"] = dict(
                rotation=(u @ vt).round(7).tolist(),
                expression={item.category_name: round(float(item.score), 6)
                            for item in result.face_blendshapes[0]
                            if item.category_name.startswith(("mouthSmile","cheekSquint","eyeSquint",
                                                              "eyeBlink","jawOpen","mouthPucker"))})
    return row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for k in ("source", "model", "output"):
        parser.add_argument(k, type=lambda p: Path(p).absolute())
    parser.add_argument("--rect", nargs=4, type=int, required=True, metavar=("LEFT","TOP","RIGHT","BOTTOM"))
    args = parser.parse_args()
    result = detect(args.source, args.model, args.rect)
    _write(args.output, result)
    print(json.dumps({k:v for k,v in result.items() if k != "points"}, ensure_ascii=False))
