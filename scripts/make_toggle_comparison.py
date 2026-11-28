"""Create a local before/after review from a known shared canvas."""
import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from natural_shaping.comparison import build, check_png_color_chunks, load_preview

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--title", default="修前修后对照")
    parser.add_argument("--preview-height", type=int, default=1200)
    parser.add_argument("--before-sha256")
    parser.add_argument("--after-sha256")
    parser.add_argument("--crop", nargs=4, type=int, metavar=("X", "Y", "WIDTH", "HEIGHT"),
                        help="apply the same oriented-pixel crop to both images")
    parser.add_argument("--confirmed-same-canvas", action="store_true",
                        help="acknowledge that equal dimensions alone do not establish registration")
    args = parser.parse_args()
    if not args.confirmed_same_canvas:
        parser.error("confirm the inputs share canvas origin and cropping")
    result = build(args.before, args.after, args.output, args.title,
                   args.preview_height, args.before_sha256, args.after_sha256, args.crop)
    print(json.dumps(result, ensure_ascii=False))


if __name__ == "__main__":
    main()
