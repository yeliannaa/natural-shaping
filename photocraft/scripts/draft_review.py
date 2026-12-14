"""Local draft advice or a read-only comparison of the same view after retouching."""
import argparse
import hashlib
import json
from pathlib import Path
import sys
from PIL import Image, ImageOps

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from natural_shaping.draft_routes import draft_routes
from natural_shaping.draft_review import review_order


def inspect(plan_path):
    spec = json.loads(plan_path.read_text("utf-8-sig"))
    if not isinstance(spec,dict) or spec.keys() - {"source","candidate","regions","same_frame"}:
        raise ValueError("Unexpected fields")
    assets = {}
    def load(name):
        path=(plan_path.parent/spec[name]).resolve(strict=True)
        with path.open("rb") as stream:
            assets[name]=hashlib.file_digest(stream,"sha256").hexdigest()
            stream.seek(0)
            with Image.open(stream) as im:
                if im.width*im.height > 24000000:
                    raise ValueError("Use a smaller inspection image")
                return ImageOps.exif_transpose(im).convert("RGB")
    source=load("source")
    params = dict(regions=spec["regions"],same_frame=spec.get("same_frame",True))
    if "candidate" not in spec:
        result=draft_routes(source.size, **params)
    else:
        result=review_order(source,load("candidate"), **params)
    return dict(result, hashes=assets)


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plan",type=Path)
    args=parser.parse_args()
    print(json.dumps(inspect(args.plan),ensure_ascii=False,indent=2))
