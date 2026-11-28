"""Compatibility entry point for the original Image handoff command."""

from pathlib import Path
import subprocess
import sys


root = Path(__file__).resolve().parents[1]
if __name__ == "__main__" and (root / "natural-shaping-core.exe").is_file():
    raise SystemExit(subprocess.call([str(root / "natural-shaping-core.exe"), "image-handoff", *sys.argv[1:]]))

sys.path.insert(0, str(root))
from natural_shaping.image_handoff import main, publish, read_request

__all__ = ["main", "publish", "read_request"]

if __name__ == "__main__":
    main()
